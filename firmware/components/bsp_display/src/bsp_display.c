// -*- coding: utf-8 -*-
// FL51277 440x1920 60Hz 原生竖屏显示 + 防撕裂双缓冲 PPA 脏区直写 + SY7200 25kHz PWM 背光
// 复用商家实机验证的 FL51277 2-Lane(0xA4=0x31) 与 APLL 71.57MHz 时序配置，
// 移除一期无需的旋转路径，专注原生竖屏低延迟、零撕裂渲染。

#include "bsp_display.h"
#include "bsp_pins.h"

#include <math.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <string.h>

#include "driver/gpio.h"
#include "driver/ledc.h"
#include "driver/ppa.h"
#include "esp_attr.h"
#include "esp_cache.h"
#include "esp_check.h"
#include "esp_clk_tree.h"
#include "esp_heap_caps.h"
#include "esp_lcd_fl7703.h"
#include "esp_lcd_mipi_dsi.h"
#include "esp_lcd_panel_ops.h"
#include "esp_ldo_regulator.h"
#include "esp_log.h"
#include "esp_lvgl_port.h"
#include "esp_private/esp_clk_tree_common.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"

static const char *TAG = "bsp_display";

#define FL51277_PHY_LDO_MV          2500
#define FL51277_LANE_RATE_MBPS      1000
#define FL51277_APLL_HZ             71570000U   // 71.57MHz / (540 * 2209) ≈ 60.0Hz
#define FL51277_DPI_CLK_MHZ         72
#define FL51277_BPP                 3U

// 厂家原始时序（勿改前后肩，否则实测出现高灰阶竖线或底部缺 2 行）
#define FL51277_HSA                 20
#define FL51277_HBP                 40
#define FL51277_HFP                 40
#define FL51277_VSA                 4
#define FL51277_VBP                 12
#define FL51277_VFP                 273

// SY7200 PWM 调光配置（25kHz，10-bit 分辨率）
#define BL_LEDC_MODE                LEDC_LOW_SPEED_MODE
#define BL_LEDC_TIMER               LEDC_TIMER_0
#define BL_LEDC_CHANNEL             LEDC_CHANNEL_0
#define BL_LEDC_FREQ_HZ             25000
#define BL_LEDC_DUTY_RES            LEDC_TIMER_10_BIT
#define BL_LEDC_MAX_DUTY            ((1U << 10) - 1U)

// 防撕裂双缓冲与 PPA 对齐参数（L2 Cache 行 128B）
#define FB_COUNT                    2
#define CACHE_ALIGN_BYTES           128U
#define MAX_DIRTY_AREAS             32
#define SYNC_TIMEOUT_MS             250

typedef struct {
    lv_area_t areas[MAX_DIRTY_AREAS];
    int cnt;
    bool full;
} dirty_set_t;

// 厂家 26 条初始化命令（0xA4 改为 0x31 启用 2-Lane）
static const fl7703_lcd_init_cmd_t s_init_cmds[] = {
    {0x99, (uint8_t[]){0x71, 0x02, 0xA2}, 3, 0},
    {0x99, (uint8_t[]){0x71, 0x02, 0xA3}, 3, 0},
    {0x99, (uint8_t[]){0x71, 0x02, 0xA4}, 3, 0},
    {0xB0, (uint8_t[]){0x22, 0x6D, 0x1E, 0x6D, 0x2F, 0x39, 0x39}, 7, 0},
    {0xB7, (uint8_t[]){0x64, 0x64}, 2, 0},
    {0xBF, (uint8_t[]){0x2F, 0x2F}, 2, 0},
    {0xD7, (uint8_t[]){0x10, 0x10, 0x20, 0x3B, 0xC0, 0xC0, 0xD0, 0xB8, 0x00, 0x28}, 10, 0},
    {0xA3, (uint8_t[]){0x40, 0x03, 0x80, 0xFF, 0x45, 0x05, 0x00, 0x00, 0x00, 0x00, 0x46, 0x00, 0x00, 0x12,
                       0x00, 0x45, 0x05, 0x00, 0x00, 0x00, 0x00, 0x46, 0x00, 0x00, 0x12, 0x20, 0x52, 0x00,
                       0x05, 0x00, 0x00, 0xFF}, 32, 0},
    {0xA4, (uint8_t[]){0x31}, 1, 0},
    {0xA6, (uint8_t[]){0x55, 0x00, 0x24, 0x55, 0x35, 0x00, 0x00, 0x03, 0x4F, 0x4F, 0x00, 0x24, 0x55, 0x37,
                       0x00, 0x00, 0x01, 0x4F, 0x4F, 0x00, 0x24, 0x55, 0x35, 0x00, 0x00, 0x03, 0x4F, 0x4F,
                       0x00, 0x24, 0x55, 0x37, 0x00, 0x00, 0x01, 0x4F, 0x4F, 0x00, 0x00, 0x06, 0x00, 0x00,
                       0x00, 0x00}, 44, 0},
    {0xA7, (uint8_t[]){0x14, 0x14, 0x00, 0x64, 0x40, 0x07, 0x16, 0x41, 0x02, 0x08, 0x07, 0x4F, 0x59, 0x00,
                       0x64, 0x40, 0x25, 0x34, 0x03, 0x04, 0x06, 0x05, 0x4F, 0x59, 0x00, 0x64, 0x40, 0x07,
                       0x16, 0x01, 0x02, 0x08, 0x07, 0x4F, 0x59, 0x00, 0x64, 0x40, 0x25, 0x34, 0x03, 0x04,
                       0x06, 0x05, 0x4F, 0x59, 0x00, 0x53}, 48, 0},
    {0xAC, (uint8_t[]){0x15, 0x16, 0x14, 0x17, 0x1A, 0x0F, 0x1B, 0x0E, 0x1C, 0x0D, 0x1C, 0x0C, 0x07, 0x06,
                       0x05, 0x04, 0x11, 0x12, 0x10, 0x13, 0x1A, 0x0B, 0x1B, 0x0A, 0x1C, 0x09, 0x1C, 0x08,
                       0x03, 0x02, 0x01, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x00}, 37, 0},
    {0xAD, (uint8_t[]){0xCC, 0x40, 0x06, 0x00, 0x06, 0x5E, 0x2F}, 7, 0},
    {0xE8, (uint8_t[]){0x30, 0x07, 0x00, 0x6B, 0x6B, 0x9C, 0x00, 0xE2, 0x04, 0x00, 0x00, 0x00, 0x00, 0xEF}, 14, 0},
    {0x75, (uint8_t[]){0x03, 0x04}, 2, 0},
    {0xE7, (uint8_t[]){0x8B, 0x3C, 0x00, 0x0C, 0xF0, 0x5D, 0x00, 0x5D, 0x00, 0x5D, 0x00, 0x5D, 0x00, 0xFF,
                       0x00, 0x08, 0x7B, 0x00, 0x00, 0xC8, 0x6A, 0x5A, 0x08, 0x1A, 0x3C, 0x00, 0xC1, 0x01,
                       0x8C, 0x01, 0x7F, 0xF0, 0x22}, 33, 0},
    {0xE9, (uint8_t[]){0x3C, 0x7F, 0x08, 0x08, 0x1A, 0x7A, 0x22, 0x1A, 0x33}, 9, 0},
    {0xA9, (uint8_t[]){0x00, 0x00, 0xF3}, 3, 0},
    {0xC8, (uint8_t[]){0x00, 0x12, 0x28, 0x39, 0x57, 0x00, 0x87, 0x03, 0xCD, 0x04, 0x11, 0x25, 0x07, 0x8C,
                       0x02, 0x21, 0xD1, 0x02, 0x08, 0x00, 0x22, 0x3C, 0x0D, 0x7A, 0x0B, 0x32, 0xDC, 0x0B,
                       0x2F, 0x0E, 0xF3, 0x72, 0x0E, 0xA4, 0xC1, 0x03, 0xD2}, 37, 0},
    {0xC9, (uint8_t[]){0x00, 0x12, 0x28, 0x39, 0x57, 0x00, 0x87, 0x03, 0xCD, 0x04, 0x11, 0x25, 0x07, 0x8C,
                       0x02, 0x21, 0xD1, 0x02, 0x08, 0x00, 0x22, 0x3C, 0x0D, 0x7A, 0x0B, 0x32, 0xDC, 0x0B,
                       0x2F, 0x0E, 0xF3, 0x72, 0x0E, 0xA4, 0xC1, 0x03, 0xD2}, 37, 0},
    {0xF1, (uint8_t[]){0x0C, 0x0C, 0x17}, 3, 0},
    {0x76, (uint8_t[]){0x04, 0x74, 0x3F}, 3, 0},
};

static const fl7703_lcd_init_cmd_t s_sleep_out_cmds[] = {
    {0x11, (uint8_t[]){0x00}, 0, 150},
    {0x99, (uint8_t[]){0x71, 0x02, 0xA2}, 3, 0},
    {0x99, (uint8_t[]){0x71, 0x02, 0xA3}, 3, 0},
    {0x99, (uint8_t[]){0x71, 0x02, 0xA4}, 3, 0},
    {0xA4, (uint8_t[]){0x31}, 1, 0},
    {0x36, (uint8_t[]){0x00}, 1, 0},
};

static esp_ldo_channel_handle_t s_phy_ldo = NULL;
static atomic_bool s_frame_submitted;
bool bsp_display_frame_submitted(void) { return atomic_load(&s_frame_submitted); }

static esp_lcd_panel_handle_t s_panel = NULL;
static ppa_client_handle_t s_ppa = NULL;
static uint8_t *s_fb[FB_COUNT] = {0};
static uint8_t *s_lv_buf = NULL;
static const size_t s_fb_bytes = (size_t)BSP_LCD_H_RES * BSP_LCD_V_RES * FL51277_BPP;
static uint8_t s_brightness = 0;
static bool s_sleeping = false;
static atomic_bool s_rot180 = false;
static bool s_fade_installed = false;

static volatile uint32_t s_vsync_count = 0;
static StaticSemaphore_t s_vsync_sem_buf;
static SemaphoreHandle_t s_vsync_sem = NULL;
static uint8_t s_fb_front = 0;
static bool s_fb_retiring[FB_COUNT] = {false};
static uint32_t s_fb_retired_at[FB_COUNT] = {0};
static dirty_set_t s_dirty_cur = {0};
static dirty_set_t s_dirty_prev = {0};
static uint8_t s_force_full = 2;

static bool IRAM_ATTR on_frame_done_isr(esp_lcd_panel_handle_t panel,
                                        esp_lcd_dpi_panel_event_data_t *edata,
                                        void *user_ctx)
{
    (void)panel;
    (void)edata;
    (void)user_ctx;
    s_vsync_count++;
    BaseType_t woken = pdFALSE;
    xSemaphoreGiveFromISR(s_vsync_sem, &woken);
    return woken == pdTRUE;
}

static esp_err_t wait_fb_writable(uint8_t idx)
{
    if (!s_fb_retiring[idx]) {
        return ESP_OK;
    }
    const int64_t deadline = esp_timer_get_time() + (int64_t)SYNC_TIMEOUT_MS * 1000LL;
    while ((uint32_t)(s_vsync_count - s_fb_retired_at[idx]) < 2U) {
        if (esp_timer_get_time() >= deadline) {
            return ESP_ERR_TIMEOUT;
        }
        xSemaphoreTake(s_vsync_sem, pdMS_TO_TICKS(5));
    }
    s_fb_retiring[idx] = false;
    return ESP_OK;
}

static inline bool area_in(const lv_area_t *a, const lv_area_t *b)
{
    return a->x1 >= b->x1 && a->y1 >= b->y1 && a->x2 <= b->x2 && a->y2 <= b->y2;
}

static inline bool area_overlap(const lv_area_t *a, const lv_area_t *b)
{
    return a->x1 <= b->x2 && b->x1 <= a->x2 && a->y1 <= b->y2 && b->y1 <= a->y2;
}

static bool area_list_merge(lv_area_t *list, int *cnt, const lv_area_t *a)
{
    for (int i = 0; i < *cnt; i++) {
        if (area_in(a, &list[i])) {
            return true;
        }
        if (area_overlap(a, &list[i])) {
            const lv_area_t u = {
                .x1 = LV_MIN(a->x1, list[i].x1),
                .y1 = LV_MIN(a->y1, list[i].y1),
                .x2 = LV_MAX(a->x2, list[i].x2),
                .y2 = LV_MAX(a->y2, list[i].y2),
            };
            if (lv_area_get_size(&u) <= lv_area_get_size(a) + lv_area_get_size(&list[i])) {
                list[i] = u;
                return true;
            }
        }
    }
    if (*cnt >= MAX_DIRTY_AREAS * 2) {
        return false;
    }
    list[(*cnt)++] = *a;
    return true;
}

static esp_err_t ppa_copy_rect(const uint8_t *src, uint8_t *dst, const lv_area_t *area)
{
    lv_area_t a = *area;
    a.x1 = LV_MAX(a.x1, 0);
    a.y1 = LV_MAX(a.y1, 0);
    a.x2 = LV_MIN(a.x2, (int32_t)BSP_LCD_H_RES - 1);
    a.y2 = LV_MIN(a.y2, (int32_t)BSP_LCD_V_RES - 1);
    if (a.x2 < a.x1 || a.y2 < a.y1) {
        return ESP_OK;
    }

    const bool r180 = atomic_load(&s_rot180);
    const ppa_srm_oper_config_t cfg = {
        .in = {
            .buffer = src,
            .pic_w = BSP_LCD_H_RES,
            .pic_h = BSP_LCD_V_RES,
            .block_w = (uint32_t)lv_area_get_width(&a),
            .block_h = (uint32_t)lv_area_get_height(&a),
            .block_offset_x = (uint32_t)a.x1,
            .block_offset_y = (uint32_t)a.y1,
            .srm_cm = PPA_SRM_COLOR_MODE_RGB888,
        },
        .out = {
            .buffer = dst,
            .buffer_size = s_fb_bytes,
            .pic_w = BSP_LCD_H_RES,
            .pic_h = BSP_LCD_V_RES,
            .block_offset_x = r180 ? (uint32_t)((int32_t)BSP_LCD_H_RES - 1 - a.x2) : (uint32_t)a.x1,
            .block_offset_y = r180 ? (uint32_t)((int32_t)BSP_LCD_V_RES - 1 - a.y2) : (uint32_t)a.y1,
            .srm_cm = PPA_SRM_COLOR_MODE_RGB888,
        },
        .rotation_angle = r180 ? PPA_SRM_ROTATION_ANGLE_180 : PPA_SRM_ROTATION_ANGLE_0,
        .scale_x = 1.0f,
        .scale_y = 1.0f,
        .mode = PPA_TRANS_MODE_BLOCKING,
    };
    return ppa_do_scale_rotate_mirror(s_ppa, &cfg);
}

static void lv_flush_cb(lv_display_t *disp, const lv_area_t *area, uint8_t *px_map)
{
    if (!s_dirty_cur.full) {
        if (s_dirty_cur.cnt < MAX_DIRTY_AREAS) {
            s_dirty_cur.areas[s_dirty_cur.cnt++] = *area;
        } else {
            s_dirty_cur.full = true;
        }
    }

    if (!lv_display_flush_is_last(disp)) {
        lv_display_flush_ready(disp);
        return;
    }

    const uint8_t back = s_fb_front ^ 1;
    esp_err_t ret = wait_fb_writable(back);
    if (ret == ESP_OK) {
        const lv_area_t all = { 0, 0, (int32_t)BSP_LCD_H_RES - 1, (int32_t)BSP_LCD_V_RES - 1 };
        static lv_area_t merged[MAX_DIRTY_AREAS * 2];
        int n = 0;
        bool full = (s_force_full > 0) || s_dirty_cur.full || s_dirty_prev.full;

        for (int i = 0; !full && i < s_dirty_cur.cnt; i++) {
            full = !area_list_merge(merged, &n, &s_dirty_cur.areas[i]);
        }
        for (int i = 0; !full && i < s_dirty_prev.cnt; i++) {
            full = !area_list_merge(merged, &n, &s_dirty_prev.areas[i]);
        }

        uint32_t px = 0;
        for (int i = 0; !full && i < n; i++) {
            px += (uint32_t)lv_area_get_size(&merged[i]);
        }

        if (full || px >= (uint32_t)lv_area_get_size(&all)) {
            ret = ppa_copy_rect(px_map, s_fb[back], &all);
        } else {
            for (int i = 0; i < n && ret == ESP_OK; i++) {
                ret = ppa_copy_rect(px_map, s_fb[back], &merged[i]);
            }
        }

        if (ret == ESP_OK) {
            // 传入 DPI 自身缓冲指针 + 1 行高度：直接切换 DMA 扫描地址，不触发 CPU 拷贝与整帧 Cache 回写
            ret = esp_lcd_panel_draw_bitmap(s_panel, 0, 0, (int)BSP_LCD_H_RES, 1, s_fb[back]);
        }
        if (ret == ESP_OK) {
            if (!atomic_load(&s_frame_submitted)) atomic_store(&s_frame_submitted, true);
            s_fb_retiring[s_fb_front] = true;
            s_fb_retired_at[s_fb_front] = s_vsync_count;
            s_fb_front = back;
            s_dirty_prev = s_dirty_cur;
            if (s_force_full > 0) {
                s_force_full--;
            }
        }
    }

    if (ret != ESP_OK) {
        s_force_full = 2;
        s_dirty_prev.cnt = 0;
        s_dirty_prev.full = true;
    }
    s_dirty_cur.cnt = 0;
    s_dirty_cur.full = false;
    lv_display_flush_ready(disp);
}

static void lv_wake_cb(lv_event_t *e)
{
    (void)e;
    lvgl_port_task_wake(LVGL_PORT_EVENT_DISPLAY, NULL);
}

static esp_err_t backlight_init(void)
{
    const ledc_timer_config_t tcfg = {
        .speed_mode = BL_LEDC_MODE,
        .duty_resolution = BL_LEDC_DUTY_RES,
        .timer_num = BL_LEDC_TIMER,
        .freq_hz = BL_LEDC_FREQ_HZ,
        .clk_cfg = LEDC_AUTO_CLK,
    };
    ESP_RETURN_ON_ERROR(ledc_timer_config(&tcfg), TAG, "背光 PWM 定时器初始化失败");

    const ledc_channel_config_t ccfg = {
        .gpio_num = BSP_PIN_LCD_BL,
        .speed_mode = BL_LEDC_MODE,
        .channel = BL_LEDC_CHANNEL,
        .intr_type = LEDC_INTR_DISABLE,
        .timer_sel = BL_LEDC_TIMER,
        .duty = 0,
        .hpoint = 0,
    };
    ESP_RETURN_ON_ERROR(ledc_channel_config(&ccfg), TAG, "背光 PWM 通道初始化失败");
    if (!s_fade_installed) {
        esp_err_t fr = ledc_fade_func_install(0);
        if (fr == ESP_OK || fr == ESP_ERR_INVALID_STATE) {
            s_fade_installed = true;
        }
    }
    s_brightness = 0;
    return ESP_OK;
}

// CIE 1931 人眼感知亮度曲线（0%->0，1..100% 平滑映射到 10-bit 占空比，低亮段极其细腻）
static uint32_t percent_to_cie_duty(uint8_t percent)
{
    if (percent == 0) {
        return 0;
    }
    if (percent >= 100) {
        return BL_LEDC_MAX_DUTY;
    }
    const float L = (float)percent;
    float y = 0.0f;
    if (L <= 8.0f) {
        y = L / 903.3f;
    } else {
        const float f = (L + 16.0f) / 116.0f;
        y = f * f * f;
    }
    uint32_t duty = (uint32_t)lroundf(y * (float)BL_LEDC_MAX_DUTY);
    if (duty < 4U) {
        duty = 4U; // 保证 SY7200 极低亮度档稳定点亮不灭灯
    }
    if (duty > BL_LEDC_MAX_DUTY) {
        duty = BL_LEDC_MAX_DUTY;
    }
    return duty;
}

static esp_err_t apply_backlight_duty(uint32_t duty, uint32_t fade_ms, bool wait_done)
{
    if (s_fade_installed && fade_ms > 0) {
        return ledc_set_fade_time_and_start(
            BL_LEDC_MODE, BL_LEDC_CHANNEL, duty, (int)fade_ms,
            wait_done ? LEDC_FADE_WAIT_DONE : LEDC_FADE_NO_WAIT);
    }
    ESP_RETURN_ON_ERROR(ledc_set_duty(BL_LEDC_MODE, BL_LEDC_CHANNEL, duty), TAG, "设置背光占空比失败");
    return ledc_update_duty(BL_LEDC_MODE, BL_LEDC_CHANNEL);
}

esp_err_t bsp_display_fade_brightness(uint8_t percent, uint32_t fade_ms)
{
    if (percent > 100) {
        percent = 100;
    }
    s_brightness = percent;
    if (s_sleeping) {
        return ESP_OK;
    }
    return apply_backlight_duty(percent_to_cie_duty(percent), fade_ms, false);
}

esp_err_t bsp_display_set_brightness(uint8_t percent)
{
    return bsp_display_fade_brightness(percent, 180);
}

uint8_t bsp_display_get_brightness(void)
{
    return s_brightness;
}

esp_err_t bsp_display_set_sleep(bool sleep)
{
    if (sleep == s_sleeping) {
        return ESP_OK;
    }
    if (sleep) {
        s_sleeping = true;
        (void)apply_backlight_duty(0, 320, true);
        if (s_panel != NULL) {
            (void)esp_lcd_panel_disp_on_off(s_panel, false);
        }
        ESP_LOGI(TAG, "屏幕已进入零漏光睡眠（DISPOFF + 背光平滑淡出）");
    } else {
        s_sleeping = false;
        if (s_panel != NULL) {
            (void)esp_lcd_panel_disp_on_off(s_panel, true);
        }
        const uint8_t target = (s_brightness >= 5) ? s_brightness : 45U;
        (void)apply_backlight_duty(percent_to_cie_duty(target), 320, false);
        ESP_LOGI(TAG, "屏幕已唤醒（目标亮度 %u%% 平滑淡入）", target);
    }
    return ESP_OK;
}

bool bsp_display_is_sleeping(void)
{
    return s_sleeping;
}

void bsp_display_set_rotation_180(bool rot180)
{
    if (atomic_exchange(&s_rot180, rot180) != rot180) {
        s_force_full = 2;
        ESP_LOGI(TAG, "屏幕方向已切换为 %s（PPA 硬件零开销）", rot180 ? "180° 倒装" : "0° 正装");
    }
}

bool bsp_display_get_rotation_180(void)
{
    return atomic_load(&s_rot180);
}

uint32_t bsp_display_get_vsync_count(void)
{
    return s_vsync_count;
}

esp_err_t bsp_display_init(uint8_t initial_brightness_pct, bool initial_rot180, lv_display_t **out_disp)
{
    ESP_RETURN_ON_FALSE(out_disp != NULL, ESP_ERR_INVALID_ARG, TAG, "out_disp 为空");
    atomic_store(&s_rot180, initial_rot180);
    s_sleeping = false;

    // 1. 先灭背光
    ESP_RETURN_ON_ERROR(backlight_init(), TAG, "背光初始化失败");

    // 2. 开启 DSI PHY LDO3 = 2.5V
    const esp_ldo_channel_config_t ldo_cfg = {
        .chan_id = BSP_LDO_CHAN_DSI_PHY,
        .voltage_mv = FL51277_PHY_LDO_MV,
    };
    ESP_RETURN_ON_ERROR(esp_ldo_acquire_channel(&ldo_cfg, &s_phy_ldo), TAG, "申请 DSI PHY LDO3 失败");

    // 3. MIPI-DSI 2-Lane @ 1000Mbps
    esp_lcd_dsi_bus_handle_t dsi_bus = NULL;
    esp_lcd_dsi_bus_config_t bus_cfg = FL7703_PANEL_BUS_DSI_2CH_CONFIG();
    bus_cfg.lane_bit_rate_mbps = FL51277_LANE_RATE_MBPS;
    bus_cfg.phy_clk_src = 0; // P4 v3.x 兼容
    ESP_RETURN_ON_ERROR(esp_lcd_new_dsi_bus(&bus_cfg, &dsi_bus), TAG, "创建 DSI 总线失败");

    esp_lcd_panel_io_handle_t io = NULL;
    const esp_lcd_dbi_io_config_t dbi_cfg = FL7703_PANEL_IO_DBI_CONFIG();
    ESP_RETURN_ON_ERROR(esp_lcd_new_panel_io_dbi(dsi_bus, &dbi_cfg, &io), TAG, "创建 DBI IO 失败");

    // 4. APLL 精确输出 71.57MHz（60.0Hz 刷新，无高灰阶竖线/缺行）
    ESP_RETURN_ON_ERROR(esp_clk_tree_enable_src(SOC_MOD_CLK_APLL, true), TAG, "APLL 上电失败");
    uint32_t apll_hz = 0;
    ESP_RETURN_ON_ERROR(esp_clk_tree_src_set_freq_hz(SOC_MOD_CLK_APLL, FL51277_APLL_HZ, &apll_hz),
                        TAG, "APLL 设频失败");

    esp_lcd_dpi_panel_config_t dpi_cfg = {
        .dpi_clk_src = MIPI_DSI_DPI_CLK_SRC_APLL,
        .dpi_clock_freq_mhz = FL51277_DPI_CLK_MHZ,
        .virtual_channel = 0,
        .in_color_format = LCD_COLOR_FMT_RGB888,
        .out_color_format = LCD_COLOR_FMT_RGB888,
        .num_fbs = FB_COUNT,
        .video_timing = {
            .h_size = BSP_LCD_H_RES,
            .v_size = BSP_LCD_V_RES,
            .hsync_pulse_width = FL51277_HSA,
            .hsync_back_porch = FL51277_HBP,
            .hsync_front_porch = FL51277_HFP,
            .vsync_pulse_width = FL51277_VSA,
            .vsync_back_porch = FL51277_VBP,
            .vsync_front_porch = FL51277_VFP,
        },
    };
    fl7703_vendor_config_t vendor_cfg = {
        .init_cmds = s_init_cmds,
        .init_cmds_size = sizeof(s_init_cmds) / sizeof(s_init_cmds[0]),
        .flags = { .use_mipi_interface = 1 },
        .mipi_config = {
            .mipi_dsi_bus = dsi_bus,
            .dpi_config = &dpi_cfg,
        },
    };
    const esp_lcd_panel_dev_config_t dev_cfg = {
        .reset_gpio_num = BSP_PIN_LCD_RST,
        .rgb_ele_order = LCD_RGB_ELEMENT_ORDER_RGB,
        .bits_per_pixel = 24,
        .vendor_config = &vendor_cfg,
    };

    ESP_RETURN_ON_ERROR(esp_lcd_new_panel_fl7703(io, &dev_cfg, &s_panel), TAG, "创建 FL51277 面板失败");
    ESP_RETURN_ON_ERROR(esp_lcd_panel_reset(s_panel), TAG, "复位屏幕失败");
    ESP_RETURN_ON_ERROR(esp_lcd_panel_init(s_panel), TAG, "初始化屏幕失败");

    void *fb0 = NULL, *fb1 = NULL;
    ESP_RETURN_ON_ERROR(esp_lcd_dpi_panel_get_frame_buffer(s_panel, FB_COUNT, &fb0, &fb1),
                        TAG, "获取 DPI 双帧缓冲失败");
    s_fb[0] = (uint8_t *)fb0;
    s_fb[1] = (uint8_t *)fb1;
    memset(s_fb[0], 0, s_fb_bytes);
    memset(s_fb[1], 0, s_fb_bytes);
    esp_cache_msync(s_fb[0], s_fb_bytes, ESP_CACHE_MSYNC_FLAG_DIR_C2M);
    esp_cache_msync(s_fb[1], s_fb_bytes, ESP_CACHE_MSYNC_FLAG_DIR_C2M);

    s_vsync_sem = xSemaphoreCreateBinaryStatic(&s_vsync_sem_buf);
    const esp_lcd_dpi_panel_event_callbacks_t cbs = {
        .on_frame_buf_complete = on_frame_done_isr,
    };
    ESP_RETURN_ON_ERROR(esp_lcd_dpi_panel_register_event_callbacks(s_panel, &cbs, NULL),
                        TAG, "注册 DPI 帧完成回调失败");

    // 5. 视频流启动后再退出睡眠并补写 2-Lane，随后开显示
    for (size_t i = 0; i < sizeof(s_sleep_out_cmds) / sizeof(s_sleep_out_cmds[0]); i++) {
        const fl7703_lcd_init_cmd_t *c = &s_sleep_out_cmds[i];
        ESP_RETURN_ON_ERROR(esp_lcd_panel_io_tx_param(io, c->cmd, c->data, c->data_bytes),
                            TAG, "退出睡眠命令 0x%02X 失败", c->cmd);
        if (c->delay_ms > 0) {
            vTaskDelay(pdMS_TO_TICKS(c->delay_ms));
        }
    }
    ESP_RETURN_ON_ERROR(esp_lcd_panel_disp_on_off(s_panel, true), TAG, "开显示失败");

    // 6. 注册 PPA SRM 客户端用于 LVGL 脏区硬件直写
    const ppa_client_config_t ppa_cfg = {
        .oper_type = PPA_OPERATION_SRM,
        .max_pending_trans_num = 1,
    };
    ESP_RETURN_ON_ERROR(ppa_register_client(&ppa_cfg, &s_ppa), TAG, "注册 PPA SRM 失败");

    // 7. 初始化 LVGL 任务与防撕裂 DIRECT 模式显示
    lvgl_port_cfg_t lv_cfg = ESP_LVGL_PORT_INIT_CONFIG();
    lv_cfg.task_stack = 16384;
    lv_cfg.task_priority = 4;
    lv_cfg.task_max_sleep_ms = 50;
    ESP_RETURN_ON_ERROR(lvgl_port_init(&lv_cfg), TAG, "初始化 esp_lvgl_port 失败");

    s_lv_buf = heap_caps_aligned_alloc(CACHE_ALIGN_BYTES, s_fb_bytes,
                                       MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
    ESP_RETURN_ON_FALSE(s_lv_buf != NULL, ESP_ERR_NO_MEM, TAG, "申请 LVGL 整屏 PSRAM 缓冲失败");
    memset(s_lv_buf, 0, s_fb_bytes);

    lv_display_t *disp = NULL;
    if (lvgl_port_lock(0)) {
        disp = lv_display_create((int32_t)BSP_LCD_H_RES, (int32_t)BSP_LCD_V_RES);
        if (disp != NULL) {
            lv_display_set_color_format(disp, LV_COLOR_FORMAT_RGB888);
            lv_display_set_buffers(disp, s_lv_buf, NULL, (uint32_t)s_fb_bytes, LV_DISPLAY_RENDER_MODE_DIRECT);
            lv_display_set_flush_cb(disp, lv_flush_cb);
            lv_display_add_event_cb(disp, lv_wake_cb, LV_EVENT_INVALIDATE_AREA, NULL);
            lv_display_add_event_cb(disp, lv_wake_cb, LV_EVENT_REFR_REQUEST, NULL);
        }
        lvgl_port_unlock();
    }
    ESP_RETURN_ON_FALSE(disp != NULL, ESP_ERR_NO_MEM, TAG, "创建 LVGL 显示失败");

    // 8. 等 3 帧黑屏稳定后，硬件 550ms CIE 曲线优雅淡入背光
    vTaskDelay(pdMS_TO_TICKS(50));
    ESP_RETURN_ON_ERROR(bsp_display_fade_brightness(initial_brightness_pct, 550), TAG, "开启背光失败");

    ESP_LOGI(TAG, "FL51277 显示就绪：%ux%u RGB888, APLL=%.2fMHz (~60Hz), PPA 防撕裂双缓冲(%s), CIE 背光=%u%%",
             BSP_LCD_H_RES, BSP_LCD_V_RES, (double)apll_hz / 1e6,
             initial_rot180 ? "180°" : "0°", s_brightness);
    *out_disp = disp;
    return ESP_OK;
}
