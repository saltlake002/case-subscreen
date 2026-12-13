// -*- coding: utf-8 -*-
// 纯自研原生 FL51277 440x1920 60Hz MIPI-DSI 驱动 + 零空转微秒级 LVGL 9 调度器
// + 防撕裂三缓冲 PPA 脏区直写 + 滑动期 PPA 硬件直出 60Hz 合成器 + SY7200 25kHz CIE 背光
// 零第三方包装层（彻底移除 esp_lcd_fl7703 与 esp_lvgl_port）

#include "bsp_display.h"
#include "bsp_pins.h"
#include "frame_plan.h"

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
#include "esp_lcd_mipi_dsi.h"
#include "esp_lcd_panel_commands.h"
#include "esp_lcd_panel_io.h"
#include "esp_lcd_panel_ops.h"
#include "esp_ldo_regulator.h"
#include "esp_log.h"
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

// FL51277 玻璃模组硬件时序（勿改前后肩，否则出现高灰阶竖线或底部缺 2 行）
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

// 防撕裂三缓冲（Triple Buffer）与 PPA 对齐参数（L2 Cache 行 128B）
#define FB_COUNT                    3
#define CACHE_ALIGN_BYTES           128U
#define SYNC_TIMEOUT_MS             250

// 自研 LVGL 调度任务参数
#define LVGL_TASK_STACK_BYTES       16384
#define LVGL_TASK_PRIO              4
#define PPA_QUEUE_DEPTH             4U

typedef struct {
    uint8_t cmd;
    const uint8_t *data;
    size_t len;
    uint16_t delay_ms;
} fl51277_cmd_t;

typedef struct {
    bool active;
    bool split_dirty;
    const uint8_t *left_rgb888;
    const uint8_t *right_rgb888;
    int32_t split_x;
    int32_t content_y;
    int32_t content_h;
    int32_t overlay_rows;
} swipe_comp_t;

// FL51277 硅片出厂寄存器初始化序列（0xA4=0x31 启用 2-Lane MIPI）
static const fl51277_cmd_t s_init_cmds[] = {
    {0x99, (const uint8_t[]){0x71, 0x02, 0xA2}, 3, 0},
    {0x99, (const uint8_t[]){0x71, 0x02, 0xA3}, 3, 0},
    {0x99, (const uint8_t[]){0x71, 0x02, 0xA4}, 3, 0},
    {0xB0, (const uint8_t[]){0x22, 0x6D, 0x1E, 0x6D, 0x2F, 0x39, 0x39}, 7, 0},
    {0xB7, (const uint8_t[]){0x64, 0x64}, 2, 0},
    {0xBF, (const uint8_t[]){0x2F, 0x2F}, 2, 0},
    {0xD7, (const uint8_t[]){0x10, 0x10, 0x20, 0x3B, 0xC0, 0xC0, 0xD0, 0xB8, 0x00, 0x28}, 10, 0},
    {0xA3, (const uint8_t[]){0x40, 0x03, 0x80, 0xFF, 0x45, 0x05, 0x00, 0x00, 0x00, 0x00, 0x46, 0x00, 0x00, 0x12,
                             0x00, 0x45, 0x05, 0x00, 0x00, 0x00, 0x00, 0x46, 0x00, 0x00, 0x12, 0x20, 0x52, 0x00,
                             0x05, 0x00, 0x00, 0xFF}, 32, 0},
    {0xA4, (const uint8_t[]){0x31}, 1, 0},
    {0xA6, (const uint8_t[]){0x55, 0x00, 0x24, 0x55, 0x35, 0x00, 0x00, 0x03, 0x4F, 0x4F, 0x00, 0x24, 0x55, 0x37,
                             0x00, 0x00, 0x01, 0x4F, 0x4F, 0x00, 0x24, 0x55, 0x35, 0x00, 0x00, 0x03, 0x4F, 0x4F,
                             0x00, 0x24, 0x55, 0x37, 0x00, 0x00, 0x01, 0x4F, 0x4F, 0x00, 0x00, 0x06, 0x00, 0x00,
                             0x00, 0x00}, 44, 0},
    {0xA7, (const uint8_t[]){0x14, 0x14, 0x00, 0x64, 0x40, 0x07, 0x16, 0x41, 0x02, 0x08, 0x07, 0x4F, 0x59, 0x00,
                             0x64, 0x40, 0x25, 0x34, 0x03, 0x04, 0x06, 0x05, 0x4F, 0x59, 0x00, 0x64, 0x40, 0x07,
                             0x16, 0x01, 0x02, 0x08, 0x07, 0x4F, 0x59, 0x00, 0x64, 0x40, 0x25, 0x34, 0x03, 0x04,
                             0x06, 0x05, 0x4F, 0x59, 0x00, 0x53}, 48, 0},
    {0xAC, (const uint8_t[]){0x15, 0x16, 0x14, 0x17, 0x1A, 0x0F, 0x1B, 0x0E, 0x1C, 0x0D, 0x1C, 0x0C, 0x07, 0x06,
                             0x05, 0x04, 0x11, 0x12, 0x10, 0x13, 0x1A, 0x0B, 0x1B, 0x0A, 0x1C, 0x09, 0x1C, 0x08,
                             0x03, 0x02, 0x01, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x00}, 37, 0},
    {0xAD, (const uint8_t[]){0xCC, 0x40, 0x06, 0x00, 0x06, 0x5E, 0x2F}, 7, 0},
    {0xE8, (const uint8_t[]){0x30, 0x07, 0x00, 0x6B, 0x6B, 0x9C, 0x00, 0xE2, 0x04, 0x00, 0x00, 0x00, 0x00, 0xEF}, 14, 0},
    {0x75, (const uint8_t[]){0x03, 0x04}, 2, 0},
    {0xE7, (const uint8_t[]){0x8B, 0x3C, 0x00, 0x0C, 0xF0, 0x5D, 0x00, 0x5D, 0x00, 0x5D, 0x00, 0x5D, 0x00, 0xFF,
                             0x00, 0x08, 0x7B, 0x00, 0x00, 0xC8, 0x6A, 0x5A, 0x08, 0x1A, 0x3C, 0x00, 0xC1, 0x01,
                             0x8C, 0x01, 0x7F, 0xF0, 0x22}, 33, 0},
    {0xE9, (const uint8_t[]){0x3C, 0x7F, 0x08, 0x08, 0x1A, 0x7A, 0x22, 0x1A, 0x33}, 9, 0},
    {0xA9, (const uint8_t[]){0x00, 0x00, 0xF3}, 3, 0},
    {0xC8, (const uint8_t[]){0x00, 0x12, 0x28, 0x39, 0x57, 0x00, 0x87, 0x03, 0xCD, 0x04, 0x11, 0x25, 0x07, 0x8C,
                             0x02, 0x21, 0xD1, 0x02, 0x08, 0x00, 0x22, 0x3C, 0x0D, 0x7A, 0x0B, 0x32, 0xDC, 0x0B,
                             0x2F, 0x0E, 0xF3, 0x72, 0x0E, 0xA4, 0xC1, 0x03, 0xD2}, 37, 0},
    {0xC9, (const uint8_t[]){0x00, 0x12, 0x28, 0x39, 0x57, 0x00, 0x87, 0x03, 0xCD, 0x04, 0x11, 0x25, 0x07, 0x8C,
                             0x02, 0x21, 0xD1, 0x02, 0x08, 0x00, 0x22, 0x3C, 0x0D, 0x7A, 0x0B, 0x32, 0xDC, 0x0B,
                             0x2F, 0x0E, 0xF3, 0x72, 0x0E, 0xA4, 0xC1, 0x03, 0xD2}, 37, 0},
    {0xF1, (const uint8_t[]){0x0C, 0x0C, 0x17}, 3, 0},
    {0x76, (const uint8_t[]){0x04, 0x74, 0x3F}, 3, 0},
};

static const fl51277_cmd_t s_sleep_out_cmds[] = {
    {LCD_CMD_SLPOUT, NULL, 0, 150},
    {0x99, (const uint8_t[]){0x71, 0x02, 0xA2}, 3, 0},
    {0x99, (const uint8_t[]){0x71, 0x02, 0xA3}, 3, 0},
    {0x99, (const uint8_t[]){0x71, 0x02, 0xA4}, 3, 0},
    {0xA4, (const uint8_t[]){0x31}, 1, 0},
    {0x36, (const uint8_t[]){0x00}, 1, 0},
};

static esp_ldo_channel_handle_t s_phy_ldo = NULL;
static esp_lcd_panel_io_handle_t s_io = NULL;
static esp_lcd_panel_handle_t s_panel = NULL;
static ppa_client_handle_t s_ppa = NULL;
// 只有 LVGL 任务提交。中断仅在一批 DMA 全部完成后通知，交换前必须收齐。
static StaticSemaphore_t s_ppa_idle_buf;
static SemaphoreHandle_t s_ppa_idle;
static atomic_uint s_ppa_pending;
static uint8_t *s_fb[FB_COUNT] = {0};
static uint8_t *s_lv_buf = NULL;
static const size_t s_fb_bytes = (size_t)BSP_LCD_H_RES * BSP_LCD_V_RES * FL51277_BPP;

static atomic_bool s_frame_submitted;
static uint8_t s_brightness = 0;
static bool s_sleeping = false;
static atomic_bool s_rot180 = false;
static bool s_fade_installed = false;

static atomic_uint s_vsync_count;
static atomic_bool s_waiting_for_fb;
static StaticSemaphore_t s_vsync_sem_buf;
static SemaphoreHandle_t s_vsync_sem = NULL;
static uint8_t s_fb_front = 0;
static bool s_fb_retiring[FB_COUNT] = {false};
static uint32_t s_fb_retired_at[FB_COUNT] = {0};
static frame_damage_t s_damage[FB_COUNT];
static frame_footer_t s_footer;
_Static_assert(FB_COUNT <= 32, "footer mask size");

static void invalidate_scan_buffers(void)
{
    frame_footer_invalidate(&s_footer);
    for (unsigned i = 0; i < FB_COUNT; i++) frame_damage_reset(&s_damage[i], true);
}

static swipe_comp_t s_swipe = {0};
static atomic_bool s_swipe_vsync_wake = false;

// 滑动微秒级性能遥测（由 $PERF 指令读取，零运行时分配与日志刷屏）
static portMUX_TYPE s_perf_lock = portMUX_INITIALIZER_UNLOCKED;
static bsp_display_perf_t s_perf_last = {0};
static int64_t s_swipe_start_us = 0;
static uint32_t s_cur_swipe_frames = 0;
static uint64_t s_cur_wait_sum_us = 0;
static uint64_t s_cur_ppa_sum_us = 0;
static uint32_t s_cur_max_frame_us = 0;
static uint32_t s_cur_max_inv_px = 0;
static atomic_uint s_total_swipe_fails = 0;
static atomic_uint s_last_capture_us = 0;
static atomic_uint s_last_restore_us = 0;

static int64_t s_refresh_us, s_landing_us;
static uint32_t s_frame_pixels, s_first_frame_us;

static void refresh_begin(lv_event_t *e)
{
    (void)e;
    s_refresh_us = esp_timer_get_time();
    s_frame_pixels = 0;
}

void bsp_display_mark_swipe_start(int64_t start_us)
{
    s_swipe_start_us = start_us;
    s_landing_us = 0;
    s_first_frame_us = 0;
    s_last_capture_us = s_last_restore_us = 0;
}

static void perf_commit_swipe_session(void)
{
    const uint32_t divisor = s_cur_swipe_frames ? s_cur_swipe_frames : 1;
    const int64_t now = esp_timer_get_time();
    const uint32_t dur_ms = (s_swipe_start_us > 0 && now > s_swipe_start_us)
                                ? (uint32_t)((now - s_swipe_start_us) / 1000LL)
                                : 0U;
    portENTER_CRITICAL(&s_perf_lock);
    s_perf_last.swipe_first_us = s_first_frame_us;
    s_perf_last.landing_frame_us = s_perf_last.landing_pixels = 0;
    s_perf_last.swipe_frames = s_cur_swipe_frames;
    s_perf_last.swipe_dur_ms = dur_ms;
    s_perf_last.swipe_avg_wait_us = (uint32_t)(s_cur_wait_sum_us / divisor);
    s_perf_last.swipe_avg_ppa_us = (uint32_t)(s_cur_ppa_sum_us / divisor);
    s_perf_last.swipe_max_frame_us = s_cur_max_frame_us;
    s_perf_last.swipe_fail_cnt = s_total_swipe_fails;
    s_perf_last.capture_last_us = s_last_capture_us;
    s_perf_last.restore_last_us = s_last_restore_us;
    s_perf_last.swipe_max_inv_px = s_cur_max_inv_px;
    portEXIT_CRITICAL(&s_perf_lock);

    s_swipe_start_us = 0;
    s_cur_swipe_frames = 0;
    s_cur_wait_sum_us = 0;
    s_cur_ppa_sum_us = 0;
    s_cur_max_frame_us = 0;
    s_cur_max_inv_px = 0;
}

void bsp_display_get_perf(bsp_display_perf_t *out)
{
    if (out == NULL) return;
    portENTER_CRITICAL(&s_perf_lock);
    *out = s_perf_last;
    out->swipe_fail_cnt = s_total_swipe_fails;
    out->capture_last_us = s_last_capture_us;
    out->restore_last_us = s_last_restore_us;
    portEXIT_CRITICAL(&s_perf_lock);
}
static bool s_canvas_ready;

// 自研 LVGL 9 调度器状态（零 esp_timer 回调、零 vTaskDelay(1) 抖动）
static StaticSemaphore_t s_lvgl_mux_buf;
static SemaphoreHandle_t s_lvgl_mux = NULL;
static TaskHandle_t s_lvgl_task = NULL;
// LVGL 的双绘制线程用默认任务通知槽做同步。事件位和唤醒信号必须独立。
static StaticSemaphore_t s_lvgl_ready_buf;
static SemaphoreHandle_t s_lvgl_ready;
static atomic_uint s_lvgl_events;
static lv_timer_t *s_ui_timer;

void bsp_lvgl_bind_ui_timer(lv_timer_t *timer)
{
    s_ui_timer = timer; // 由 UI 初始化在 LVGL 锁内绑定
    bsp_lvgl_wake(BSP_LVGL_EVT_USER);
}

bool bsp_display_frame_submitted(void) { return atomic_load(&s_frame_submitted); }

bool bsp_lvgl_lock(uint32_t timeout_ms)
{
    if (s_lvgl_mux == NULL) {
        return false;
    }
    const TickType_t ticks = (timeout_ms == 0) ? portMAX_DELAY : pdMS_TO_TICKS(timeout_ms);
    return xSemaphoreTakeRecursive(s_lvgl_mux, ticks) == pdTRUE;
}

void bsp_lvgl_unlock(void)
{
    if (s_lvgl_mux != NULL) {
        xSemaphoreGiveRecursive(s_lvgl_mux);
    }
}

void bsp_lvgl_wake(uint32_t event_bits)
{
    if (!s_lvgl_ready || !event_bits) return;
    if (atomic_fetch_or(&s_lvgl_events, event_bits) != 0U) return;
    if (xPortInIsrContext() == pdTRUE) {
        BaseType_t woken = pdFALSE;
        xSemaphoreGiveFromISR(s_lvgl_ready, &woken);
        if (woken == pdTRUE) portYIELD_FROM_ISR();
    } else {
        xSemaphoreGive(s_lvgl_ready);
    }
}

static uint32_t lvgl_hw_tick_ms_cb(void)
{
    return (uint32_t)(esp_timer_get_time() / 1000ULL);
}

static void lvgl_timer_changed(void *data)
{
    (void)data;
    // 当前 handler 会自己重算下次期限。仅跨任务修改需要打断等待。
    if (xTaskGetCurrentTaskHandle() != s_lvgl_task) {
        bsp_lvgl_wake(BSP_LVGL_EVT_DISPLAY);
    }
}

static void lvgl_scheduler_task(void *arg)
{
    TaskHandle_t starter = (TaskHandle_t)arg;

    lv_init();
    lv_tick_set_cb(lvgl_hw_tick_ms_cb);
    lv_timer_handler_set_resume_cb(lvgl_timer_changed, NULL);
    xTaskNotifyGive(starter);

    TickType_t wait_ticks = portMAX_DELAY;
    while (true) {
        (void)xSemaphoreTake(s_lvgl_ready, wait_ticks);
        if (!bsp_lvgl_lock(0)) continue;
        const unsigned ev = atomic_exchange(&s_lvgl_events, 0U);
        if ((ev & BSP_LVGL_EVT_TOUCH) != 0U) {
            for (lv_indev_t *in = lv_indev_get_next(NULL); in; in = lv_indev_get_next(in)) {
                if (lv_indev_get_type(in) == LV_INDEV_TYPE_POINTER) lv_indev_read(in);
            }
        }
        // 类似 iOS CADisplayLink：滑动惯性动画期间由硬件 60Hz VSYNC 同步推进弹簧并立刻合成，
        // 彻底消除 anim_timer 与 refr_timer 相位错开造成的离手 1~2 帧顿挫
        const bool was_swipe = s_swipe.active;
        if (s_swipe.active && (ev & BSP_LVGL_EVT_VSYNC) != 0U && lv_anim_count_running() > 0U) {
            lv_anim_refr_now();
        }
        // 仅当本次触控/VSYNC 真的推动了 split_x（或刚完成无缝落地）且下一背板可写时，立刻就绪 refr_timer
        if ((s_swipe.active && s_swipe.split_dirty) || (was_swipe && !s_swipe.active)) {
            const uint8_t next_back = (uint8_t)((s_fb_front + 1U) % FB_COUNT);
            if (!s_fb_retiring[next_back] ||
                (uint32_t)(s_vsync_count - s_fb_retired_at[next_back]) >= 2U) {
                lv_display_t *d = lv_display_get_default();
                lv_timer_t *rt = d ? lv_display_get_refr_timer(d) : NULL;
                if (rt != NULL) lv_timer_ready(rt);
            }
        }
        // 通知只能唤醒任务，必须在本线程使定时器到期才能及时消费请求。
        if (s_ui_timer && (ev & BSP_LVGL_EVT_USER)) lv_timer_ready(s_ui_timer);
        const uint32_t next_ms = lv_timer_handler();
        bsp_lvgl_unlock();
        wait_ticks = next_ms == LV_NO_TIMER_READY ? portMAX_DELAY :
                     pdMS_TO_TICKS(LV_MAX(1U, next_ms));
        if (wait_ticks == 0) wait_ticks = 1;
    }
}

static esp_err_t lvgl_scheduler_start(void)
{
    s_lvgl_ready = xSemaphoreCreateBinaryStatic(&s_lvgl_ready_buf);
    ESP_RETURN_ON_FALSE(s_lvgl_ready != NULL, ESP_ERR_NO_MEM, TAG, "创建 LVGL 唤醒信号失败");
    s_lvgl_mux = xSemaphoreCreateRecursiveMutexStatic(&s_lvgl_mux_buf);
    ESP_RETURN_ON_FALSE(s_lvgl_mux != NULL, ESP_ERR_NO_MEM, TAG, "创建 LVGL 互斥锁失败");

    BaseType_t ok = xTaskCreateWithCaps(
        lvgl_scheduler_task, "lvgl_core", LVGL_TASK_STACK_BYTES,
        xTaskGetCurrentTaskHandle(), LVGL_TASK_PRIO, &s_lvgl_task,
        MALLOC_CAP_INTERNAL | MALLOC_CAP_8BIT);
    if (ok != pdPASS) {
        ok = xTaskCreate(lvgl_scheduler_task, "lvgl_core", LVGL_TASK_STACK_BYTES,
                         xTaskGetCurrentTaskHandle(), LVGL_TASK_PRIO, &s_lvgl_task);
    }
    ESP_RETURN_ON_FALSE(ok == pdPASS, ESP_ERR_NO_MEM, TAG, "创建自研 LVGL 调度任务失败");
    ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
    return ESP_OK;
}

static esp_err_t fl51277_send_cmds(const fl51277_cmd_t *cmds, size_t count)
{
    for (size_t i = 0; i < count; i++) {
        ESP_RETURN_ON_ERROR(
            esp_lcd_panel_io_tx_param(s_io, cmds[i].cmd, cmds[i].data, cmds[i].len),
            TAG, "发送 FL51277 命令 0x%02X 失败", cmds[i].cmd);
        if (cmds[i].delay_ms > 0) {
            vTaskDelay(pdMS_TO_TICKS(cmds[i].delay_ms));
        }
    }
    return ESP_OK;
}

static esp_err_t fl51277_hw_reset(void)
{
    const gpio_config_t cfg = {
        .pin_bit_mask = 1ULL << BSP_PIN_LCD_RST,
        .mode = GPIO_MODE_OUTPUT,
        .pull_up_en = GPIO_PULLUP_DISABLE,
        .pull_down_en = GPIO_PULLDOWN_DISABLE,
        .intr_type = GPIO_INTR_DISABLE,
    };
    ESP_RETURN_ON_ERROR(gpio_config(&cfg), TAG, "配置 LCD/TP 共用复位脚失败");
    gpio_set_level(BSP_PIN_LCD_RST, 1);
    vTaskDelay(pdMS_TO_TICKS(5));
    gpio_set_level(BSP_PIN_LCD_RST, 0);
    vTaskDelay(pdMS_TO_TICKS(10));
    gpio_set_level(BSP_PIN_LCD_RST, 1);
    vTaskDelay(pdMS_TO_TICKS(120));
    return ESP_OK;
}

static bool IRAM_ATTR on_frame_done_isr(esp_lcd_panel_handle_t panel,
                                        esp_lcd_dpi_panel_event_data_t *edata,
                                        void *user_ctx)
{
    (void)panel;
    (void)edata;
    (void)user_ctx;
    s_vsync_count++;
    BaseType_t woken = pdFALSE;
    if (atomic_load(&s_waiting_for_fb)) {
        xSemaphoreGiveFromISR(s_vsync_sem, &woken);
    }
    if (atomic_load(&s_swipe_vsync_wake) && s_lvgl_ready != NULL) {
        if (atomic_fetch_or(&s_lvgl_events, BSP_LVGL_EVT_VSYNC) == 0U) {
            xSemaphoreGiveFromISR(s_lvgl_ready, &woken);
        }
    }
    return woken == pdTRUE;
}

static esp_err_t wait_fb_writable(uint8_t idx)
{
    if (!s_fb_retiring[idx]) {
        return ESP_OK;
    }
    if ((uint32_t)(s_vsync_count - s_fb_retired_at[idx]) >= 2U) {
        s_fb_retiring[idx] = false;
        return ESP_OK;
    }
    const int64_t deadline = esp_timer_get_time() + (int64_t)SYNC_TIMEOUT_MS * 1000LL;
    // 先布置等待，再读一次计数，覆盖刚好在这里抵达的帧完成中断。
    atomic_store(&s_waiting_for_fb, true);
    while ((uint32_t)(s_vsync_count - s_fb_retired_at[idx]) < 2U) {
        // 由帧完成中断唤醒，不再每 5ms 轮询。
        const int64_t remaining = deadline - esp_timer_get_time();
        if (remaining <= 0) {
            atomic_store(&s_waiting_for_fb, false);
            return ESP_ERR_TIMEOUT;
        }
        xSemaphoreTake(s_vsync_sem, pdMS_TO_TICKS((remaining + 999) / 1000));
    }
    atomic_store(&s_waiting_for_fb, false);
    s_fb_retiring[idx] = false;
    return ESP_OK;
}

static bool IRAM_ATTR on_ppa_done(ppa_client_handle_t client, ppa_event_data_t *event, void *ctx)
{
    (void)client;
    (void)event;
    BaseType_t wake = pdFALSE;
    // 同步快照操作不属于异步帧批次。
    if (ctx && atomic_fetch_sub(&s_ppa_pending, 1U) == 1U) {
        xSemaphoreGiveFromISR(s_ppa_idle, &wake);
    }
    return wake == pdTRUE;
}

static void ppa_drain(void)
{
    // 信号可能来自已完成的短批次，以计数为准。不能提前归还 DMA 仍在读取的画布。
    while (atomic_load(&s_ppa_pending) != 0) xSemaphoreTake(s_ppa_idle, portMAX_DELAY);
}

static esp_err_t ppa_copy_subrect(const uint8_t *src, uint32_t src_w, uint32_t src_h,
                                  int32_t src_x, int32_t src_y, int32_t blk_w, int32_t blk_h,
                                  uint8_t *dst_fb, int32_t dst_x, int32_t dst_y)
{
    if (blk_w <= 0 || blk_h <= 0) {
        return ESP_OK;
    }
    const bool r180 = atomic_load(&s_rot180);
    const uint32_t out_x = frame_origin(dst_x, blk_w, BSP_LCD_H_RES, r180);
    const uint32_t out_y = frame_origin(dst_y, blk_h, BSP_LCD_V_RES, r180);

    const ppa_srm_oper_config_t cfg = {
        .in = {
            .buffer = src,
            .pic_w = src_w,
            .pic_h = src_h,
            .block_w = (uint32_t)blk_w,
            .block_h = (uint32_t)blk_h,
            .block_offset_x = (uint32_t)src_x,
            .block_offset_y = (uint32_t)src_y,
            .srm_cm = PPA_SRM_COLOR_MODE_RGB888,
        },
        .out = {
            .buffer = dst_fb,
            .buffer_size = s_fb_bytes,
            .pic_w = BSP_LCD_H_RES,
            .pic_h = BSP_LCD_V_RES,
            .block_offset_x = out_x,
            .block_offset_y = out_y,
            .srm_cm = PPA_SRM_COLOR_MODE_RGB888,
        },
        .rotation_angle = r180 ? PPA_SRM_ROTATION_ANGLE_180 : PPA_SRM_ROTATION_ANGLE_0,
        .scale_x = 1.0f,
        .scale_y = 1.0f,
        .mode = PPA_TRANS_MODE_NON_BLOCKING,
        .user_data = &s_ppa_pending,
    };
    if (atomic_load(&s_ppa_pending) >= PPA_QUEUE_DEPTH) ppa_drain();
    atomic_fetch_add(&s_ppa_pending, 1U);
    const esp_err_t result = ppa_do_scale_rotate_mirror(s_ppa, &cfg);
    if (result != ESP_OK) atomic_fetch_sub(&s_ppa_pending, 1U);
    return result;
}

static esp_err_t ppa_copy_rect(const uint8_t *src, uint8_t *dst, frame_rect_t a)
{
    return ppa_copy_subrect(src, BSP_LCD_H_RES, BSP_LCD_V_RES,
                            a.x1, a.y1, a.x2 - a.x1 + 1, a.y2 - a.y1 + 1,
                            dst, a.x1, a.y1);
}

static esp_err_t submit_fb_swap(uint8_t back)
{
    // 传入 DPI 自身缓冲指针 + 1 行高度：直接切换 DMA 扫描地址，不触发 CPU 拷贝与整帧 Cache 回写
    esp_err_t ret = esp_lcd_panel_draw_bitmap(s_panel, 0, 0, (int)BSP_LCD_H_RES, 1, s_fb[back]);
    if (ret == ESP_OK) {
        if (!atomic_load(&s_frame_submitted)) atomic_store(&s_frame_submitted, true);
        s_fb_retiring[s_fb_front] = true;
        s_fb_retired_at[s_fb_front] = s_vsync_count;
        s_fb_front = back;
    }
    return ret;
}

static void lv_flush_cb(lv_display_t *disp, const lv_area_t *area, uint8_t *px_map)
{
    s_frame_pixels += (uint32_t)lv_area_get_size(area);
    if (s_swipe.active) {
        if (s_frame_pixels > s_cur_max_inv_px) s_cur_max_inv_px = s_frame_pixels;
        if (area->y2 >= s_swipe.content_y + s_swipe.content_h) frame_footer_invalidate(&s_footer);
    } else {
        const frame_rect_t dirty = {
            LV_MAX(area->x1, 0), LV_MAX(area->y1, 0),
            LV_MIN(area->x2, (int32_t)BSP_LCD_H_RES - 1),
            LV_MIN(area->y2, (int32_t)BSP_LCD_V_RES - 1),
        };
        if (dirty.x1 <= dirty.x2 && dirty.y1 <= dirty.y2) {
            for (unsigned i = 0; i < FB_COUNT; i++) frame_damage_add(&s_damage[i], dirty);
        }
    }

    if (!lv_display_flush_is_last(disp)) {
        lv_display_flush_ready(disp);
        return;
    }

    const int64_t t_flush0 = esp_timer_get_time();
    const uint8_t back = (uint8_t)((s_fb_front + 1U) % FB_COUNT);
    esp_err_t ret = wait_fb_writable(back);
    const int64_t t_after_wait = esp_timer_get_time();

    if (ret == ESP_OK && s_swipe.active && s_swipe.left_rgb888 != NULL) {
        // 滑动期由 PPA 拼出左右页面，并同步顶部光带与底部 Dock。
        const int32_t sx = LV_CLAMP(0, s_swipe.split_x, (int32_t)BSP_LCD_H_RES);
        const int32_t cy = s_swipe.content_y;
        const int32_t ch = s_swipe.content_h;
        const int32_t skip = s_swipe.overlay_rows;
        const int32_t top = cy + skip;
        const int32_t w_left = (int32_t)BSP_LCD_H_RES - sx;

        if (w_left > 0) {
            ret = ppa_copy_subrect(s_swipe.left_rgb888, BSP_LCD_H_RES, (uint32_t)ch,
                                   sx, skip, w_left, ch - skip, s_fb[back], 0, top);
        }
        if (ret == ESP_OK && sx > 0 && s_swipe.right_rgb888 != NULL) {
            ret = ppa_copy_subrect(s_swipe.right_rgb888, BSP_LCD_H_RES, (uint32_t)ch,
                                   0, skip, sx, ch - skip, s_fb[back], w_left, top);
        }
        // 快照跳过顶部覆盖行，避免重复搬运。底栏只在各背板首次使用或变化时同步。
        if (ret == ESP_OK && top > 0) {
            ret = ppa_copy_subrect(px_map, BSP_LCD_H_RES, BSP_LCD_V_RES,
                                   0, 0, BSP_LCD_H_RES, top, s_fb[back], 0, 0);
        }
        const int32_t fy = cy + ch;
        const int32_t fh = (int32_t)BSP_LCD_V_RES - fy;
        if (ret == ESP_OK && fh > 0 && frame_footer_pending(&s_footer, back)) {
            ret = ppa_copy_subrect(px_map, BSP_LCD_H_RES, BSP_LCD_V_RES,
                                   0, fy, BSP_LCD_H_RES, fh, s_fb[back], 0, fy);
        }
    } else if (ret == ESP_OK) {
        const frame_damage_t *d = &s_damage[back];
        const frame_rect_t all = {0, 0, BSP_LCD_H_RES - 1, BSP_LCD_V_RES - 1};
        if (frame_needs_full(d, frame_pixels(all))) {
            ret = ppa_copy_rect(px_map, s_fb[back], all);
        } else {
            for (unsigned i = 0; i < d->count && ret == ESP_OK; i++) {
                ret = ppa_copy_rect(px_map, s_fb[back], d->rects[i]);
            }
        }
    }

    // 出错也先排空已提交的 DMA。仅成功提交的背板可以清掉其历史脏区。
    ppa_drain();
    const int64_t t_after_ppa = esp_timer_get_time();
    if (ret == ESP_OK) ret = submit_fb_swap(back);
    s_canvas_ready = ret == ESP_OK && !s_swipe.active;
    if (ret != ESP_OK) {
        if (s_swipe.active) s_total_swipe_fails++;
        invalidate_scan_buffers();
        ESP_LOGW(TAG, "送屏失败，下一帧重新同步: %s", esp_err_to_name(ret));
    } else {
        frame_damage_reset(&s_damage[back], s_swipe.active);
        if (s_swipe.active) {
            s_swipe.split_dirty = false;
            frame_footer_commit(&s_footer, back);
            if (s_cur_swipe_frames == 0) {
                s_first_frame_us = (uint32_t)(esp_timer_get_time() - s_swipe_start_us);
            }
            s_cur_swipe_frames++;
            s_cur_wait_sum_us += (uint64_t)(t_after_wait - t_flush0);
            s_cur_ppa_sum_us += (uint64_t)(t_after_ppa - t_after_wait);
            const uint32_t f_us = (uint32_t)(esp_timer_get_time() - s_refresh_us);
            if (f_us > s_cur_max_frame_us) s_cur_max_frame_us = f_us;
        } else if (s_landing_us) {
            const uint32_t elapsed = (uint32_t)(esp_timer_get_time() - s_landing_us);
            portENTER_CRITICAL(&s_perf_lock);
            s_perf_last.landing_frame_us = elapsed;
            s_perf_last.landing_pixels = s_frame_pixels;
            portEXIT_CRITICAL(&s_perf_lock);
            s_landing_us = 0;
        }
    }
    lv_display_flush_ready(disp);
}

static void swipe_invalidate_cb(lv_event_t *event)
{
    // 滑动时内容由 PPA 从快照合成。只需让 LVGL 调度一次 flush。
    // 兼容 ±1px 防残影微移（y1 可为 -1，y2 可达 content_y + content_h），同时绝不吞掉底栏（y2 > content_h）。
    lv_area_t *a = lv_event_get_invalidated_area(event);
    if (s_swipe.active && a &&
        a->y1 < s_swipe.content_y + s_swipe.content_h &&
        a->y2 <= s_swipe.content_y + s_swipe.content_h) {
        *a = (lv_area_t){0, 0, BSP_LCD_H_RES - 1, LV_MAX(1, s_swipe.content_y + s_swipe.overlay_rows) - 1};
    }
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
        s_swipe.active = false;
        s_swipe.split_dirty = false;
        atomic_store(&s_swipe_vsync_wake, false);
        s_canvas_ready = false;
        (void)apply_backlight_duty(0, 260, true);
        if (s_io != NULL) {
            (void)esp_lcd_panel_io_tx_param(s_io, LCD_CMD_DISPOFF, NULL, 0);
            vTaskDelay(pdMS_TO_TICKS(20));
            (void)esp_lcd_panel_io_tx_param(s_io, LCD_CMD_SLPIN, NULL, 0);
            vTaskDelay(pdMS_TO_TICKS(60));
        }
        ESP_LOGI(TAG, "FL51277 已进入真深度睡眠（DISPOFF + SLPIN + 背光归零）");
    } else {
        s_sleeping = false;
        if (s_io != NULL) {
            (void)fl51277_send_cmds(s_sleep_out_cmds, sizeof(s_sleep_out_cmds) / sizeof(s_sleep_out_cmds[0]));
            (void)esp_lcd_panel_io_tx_param(s_io, LCD_CMD_DISPON, NULL, 0);
        }
        invalidate_scan_buffers();
        const uint8_t target = (s_brightness >= 5) ? s_brightness : 45U;
        (void)apply_backlight_duty(percent_to_cie_duty(target), 280, false);
        ESP_LOGI(TAG, "FL51277 已从深度睡眠唤醒（SLPOUT + 2-Lane 恢复，目标亮度 %u%%）", target);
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
        invalidate_scan_buffers();
        ESP_LOGI(TAG, "屏幕方向已切换为 %s（PPA 硬件旋转）", rot180 ? "180° 倒装" : "0° 正装");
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

esp_err_t bsp_display_capture_lv_region(uint8_t *dst_rgb888, size_t dst_bytes,
                                        int32_t y_offset, int32_t height)
{
    if (s_lv_buf == NULL || dst_rgb888 == NULL || y_offset < 0 || height <= 0 ||
        height > (int32_t)BSP_LCD_V_RES || y_offset > (int32_t)BSP_LCD_V_RES - height) {
        return ESP_ERR_INVALID_ARG;
    }
    // 刚退出合成时画布尚未重建，连续反向切页应改从控件树取快照。
    if (!s_canvas_ready || s_swipe.active) return ESP_ERR_INVALID_STATE;
    const size_t row_bytes = (size_t)BSP_LCD_H_RES * FL51277_BPP;
    const size_t copy_bytes = row_bytes * (size_t)height;
    if (dst_bytes < copy_bytes) {
        return ESP_ERR_INVALID_SIZE;
    }
    const int64_t t0 = esp_timer_get_time();
    // 快照始终保持逻辑坐标，倒装只在最终送屏时执行一次。
    const size_t aligned = (copy_bytes + CACHE_ALIGN_BYTES - 1U) & ~(CACHE_ALIGN_BYTES - 1U);
    if (s_ppa && dst_bytes >= aligned && (uintptr_t)dst_rgb888 % CACHE_ALIGN_BYTES == 0) {
        const ppa_srm_oper_config_t capture = {
            .in = {
                .buffer = s_lv_buf, .pic_w = BSP_LCD_H_RES, .pic_h = BSP_LCD_V_RES,
                .block_w = BSP_LCD_H_RES, .block_h = height, .block_offset_y = y_offset,
                .srm_cm = PPA_SRM_COLOR_MODE_RGB888,
            },
            .out = {
                .buffer = dst_rgb888, .buffer_size = aligned,
                .pic_w = BSP_LCD_H_RES, .pic_h = height, .srm_cm = PPA_SRM_COLOR_MODE_RGB888,
            },
            .scale_x = 1.0f, .scale_y = 1.0f,
            .rotation_angle = PPA_SRM_ROTATION_ANGLE_0,
            .mode = PPA_TRANS_MODE_BLOCKING,
        };
        if (ppa_do_scale_rotate_mirror(s_ppa, &capture) == ESP_OK) {
            s_last_capture_us = (uint32_t)(esp_timer_get_time() - t0);
            return ESP_OK;
        }
    }
    memcpy(dst_rgb888, s_lv_buf + row_bytes * (size_t)y_offset, copy_bytes);
    s_last_capture_us = (uint32_t)(esp_timer_get_time() - t0);
    return ESP_OK;
}

esp_err_t bsp_display_finish_swipe_seamless(const uint8_t *landed_rgb888,
                                            size_t src_bytes,
                                            int32_t content_y,
                                            int32_t content_h,
                                            int32_t overlay_rows)
{
    if (!s_swipe.active) {
        return ESP_OK;
    }
    s_landing_us = esp_timer_get_time();
    perf_commit_swipe_session();

    const size_t row_bytes = (size_t)BSP_LCD_H_RES * FL51277_BPP;
    const size_t need_bytes = row_bytes * (size_t)content_h;
    const int32_t skip = LV_CLAMP(0, overlay_rows, content_h);
    const int32_t copy_h = content_h - skip;
    esp_err_t ret = ESP_ERR_INVALID_ARG;

    if (s_lv_buf != NULL && landed_rgb888 != NULL && src_bytes >= need_bytes &&
        content_y >= 0 && content_h > 0 && (content_y + content_h) <= (int32_t)BSP_LCD_V_RES &&
        copy_h > 0) {
        const int64_t t0 = esp_timer_get_time();
        if (s_ppa != NULL) {
            ppa_drain();
            const ppa_srm_oper_config_t restore = {
                .in = {
                    .buffer = landed_rgb888,
                    .pic_w = BSP_LCD_H_RES,
                    .pic_h = (uint32_t)content_h,
                    .block_w = BSP_LCD_H_RES,
                    .block_h = (uint32_t)copy_h,
                    .block_offset_x = 0,
                    .block_offset_y = (uint32_t)skip,
                    .srm_cm = PPA_SRM_COLOR_MODE_RGB888,
                },
                .out = {
                    .buffer = s_lv_buf,
                    .buffer_size = s_fb_bytes,
                    .pic_w = BSP_LCD_H_RES,
                    .pic_h = BSP_LCD_V_RES,
                    .block_offset_x = 0,
                    .block_offset_y = (uint32_t)(content_y + skip),
                    .srm_cm = PPA_SRM_COLOR_MODE_RGB888,
                },
                .scale_x = 1.0f,
                .scale_y = 1.0f,
                .rotation_angle = PPA_SRM_ROTATION_ANGLE_0,
                .mode = PPA_TRANS_MODE_BLOCKING,
            };
            ret = ppa_do_scale_rotate_mirror(s_ppa, &restore);
        }
        if (ret != ESP_OK) {
            memcpy(s_lv_buf + row_bytes * (size_t)(content_y + skip),
                   landed_rgb888 + row_bytes * (size_t)skip,
                   row_bytes * (size_t)copy_h);
            ret = ESP_OK;
        }
        s_last_restore_us = (uint32_t)(esp_timer_get_time() - t0);
    }

    s_swipe.active = false;
    s_swipe.split_dirty = false;
    s_swipe.left_rgb888 = NULL;
    s_swipe.right_rgb888 = NULL;
    atomic_store(&s_swipe_vsync_wake, false);

    // 必须将全部 3 块扫描缓冲都标为需整帧 PPA 同步：
    // on_tileview_scroll(split_x=0) 与 LV_EVENT_SCROLL_END 可能在同一 lv_timer_handler 周期触发，
    // 此时前台 s_fb[s_fb_front] 尚未刷新，仍残留前一帧带偏移的 split_x!=0 画面；
    // 若跳过前台标脏，后续每 3 帧轮转回该缓冲就会导致整页左右持续抽搐。
    invalidate_scan_buffers();
    s_canvas_ready = (ret == ESP_OK);
    return ret;
}

void bsp_display_set_swipe_frame(const uint8_t *left_rgb888,
                                 const uint8_t *right_rgb888,
                                 int32_t split_x,
                                 int32_t content_y,
                                 int32_t content_h,
                                 int32_t overlay_rows)
{
    if (!s_swipe.active || s_swipe.content_y != content_y || s_swipe.content_h != content_h) {
        frame_footer_invalidate(&s_footer);
    }
    const bool changed = !s_swipe.active ||
                         s_swipe.split_x != split_x ||
                         s_swipe.left_rgb888 != left_rgb888 ||
                         s_swipe.right_rgb888 != right_rgb888;
    s_swipe.overlay_rows = LV_CLAMP(0, overlay_rows, content_h);
    s_swipe.left_rgb888 = left_rgb888;
    s_swipe.right_rgb888 = right_rgb888;
    s_swipe.split_x = split_x;
    s_swipe.content_y = content_y;
    s_swipe.content_h = content_h;
    s_swipe.active = (left_rgb888 != NULL && content_h > 0);
    if (changed) {
        s_swipe.split_dirty = s_swipe.active;
    }
    atomic_store(&s_swipe_vsync_wake, s_swipe.active);
}

void bsp_display_clear_swipe_frame(void)
{
    if (s_swipe.active) {
        s_landing_us = esp_timer_get_time();
        perf_commit_swipe_session();
        s_swipe.active = false;
        s_swipe.split_dirty = false;
        s_swipe.left_rgb888 = NULL;
        s_swipe.right_rgb888 = NULL;
        atomic_store(&s_swipe_vsync_wake, false);
        invalidate_scan_buffers();
    }
}

esp_err_t bsp_display_init(uint8_t initial_brightness_pct, bool initial_rot180, lv_display_t **out_disp)
{
    ESP_RETURN_ON_FALSE(out_disp != NULL, ESP_ERR_INVALID_ARG, TAG, "out_disp 为空");
    atomic_store(&s_rot180, initial_rot180);
    s_sleeping = false;
    s_swipe.active = false;

    invalidate_scan_buffers();

    // 1. 先灭背光
    ESP_RETURN_ON_ERROR(backlight_init(), TAG, "背光初始化失败");

    // 2. 开启 DSI PHY LDO3 = 2.5V
    const esp_ldo_channel_config_t ldo_cfg = {
        .chan_id = BSP_LDO_CHAN_DSI_PHY,
        .voltage_mv = FL51277_PHY_LDO_MV,
    };
    ESP_RETURN_ON_ERROR(esp_ldo_acquire_channel(&ldo_cfg, &s_phy_ldo), TAG, "申请 DSI PHY LDO3 失败");

    // 3. 原生 MIPI-DSI 2-Lane @ 1000Mbps + DBI 命令通道（无第三方包装）
    esp_lcd_dsi_bus_handle_t dsi_bus = NULL;
    const esp_lcd_dsi_bus_config_t bus_cfg = {
        .bus_id = 0,
        .num_data_lanes = 2,
        .phy_clk_src = 0, // 0 = P4X rev3 自动选 XTAL 参考时钟
        .lane_bit_rate_mbps = FL51277_LANE_RATE_MBPS,
    };
    ESP_RETURN_ON_ERROR(esp_lcd_new_dsi_bus(&bus_cfg, &dsi_bus), TAG, "创建 DSI 总线失败");

    const esp_lcd_dbi_io_config_t dbi_cfg = {
        .virtual_channel = 0,
        .lcd_cmd_bits = 8,
        .lcd_param_bits = 8,
    };
    ESP_RETURN_ON_ERROR(esp_lcd_new_panel_io_dbi(dsi_bus, &dbi_cfg, &s_io), TAG, "创建 DBI IO 失败");

    // 4. 硬件复位（共用 GPIO26，仅此处唯一一次脉冲）并下发 FL51277 硅片初始化序列
    ESP_RETURN_ON_ERROR(fl51277_hw_reset(), TAG, "FL51277 硬件复位失败");
    ESP_RETURN_ON_ERROR(fl51277_send_cmds(s_init_cmds, sizeof(s_init_cmds) / sizeof(s_init_cmds[0])),
                        TAG, "FL51277 初始化序列下发失败");

    // 5. APLL 精确输出 71.57MHz（60.0Hz 刷新）并直接创建 DPI 三缓冲面板
    ESP_RETURN_ON_ERROR(esp_clk_tree_enable_src(SOC_MOD_CLK_APLL, true), TAG, "APLL 上电失败");
    uint32_t apll_hz = 0;
    ESP_RETURN_ON_ERROR(esp_clk_tree_src_set_freq_hz(SOC_MOD_CLK_APLL, FL51277_APLL_HZ, &apll_hz),
                        TAG, "APLL 设频失败");

    const esp_lcd_dpi_panel_config_t dpi_cfg = {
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
    ESP_RETURN_ON_ERROR(esp_lcd_new_panel_dpi(dsi_bus, &dpi_cfg, &s_panel), TAG, "创建 MIPI DPI 面板失败");
    ESP_RETURN_ON_ERROR(esp_lcd_panel_init(s_panel), TAG, "启动 MIPI DPI 视频流失败");

    void *fb0 = NULL, *fb1 = NULL, *fb2 = NULL;
    ESP_RETURN_ON_ERROR(esp_lcd_dpi_panel_get_frame_buffer(s_panel, FB_COUNT, &fb0, &fb1, &fb2),
                        TAG, "获取 DPI 三帧缓冲失败");
    s_fb[0] = (uint8_t *)fb0;
    s_fb[1] = (uint8_t *)fb1;
    s_fb[2] = (uint8_t *)fb2;
    for (int i = 0; i < FB_COUNT; i++) {
        memset(s_fb[i], 0, s_fb_bytes);
        esp_cache_msync(s_fb[i], s_fb_bytes, ESP_CACHE_MSYNC_FLAG_DIR_C2M);
    }

    s_vsync_sem = xSemaphoreCreateBinaryStatic(&s_vsync_sem_buf);
    const esp_lcd_dpi_panel_event_callbacks_t cbs = {
        .on_frame_buf_complete = on_frame_done_isr,
    };
    ESP_RETURN_ON_ERROR(esp_lcd_dpi_panel_register_event_callbacks(s_panel, &cbs, NULL),
                        TAG, "注册 DPI 帧完成回调失败");

    // 6. 视频流建立后退出睡眠、锁定 2-Lane 并点亮面板
    ESP_RETURN_ON_ERROR(fl51277_send_cmds(s_sleep_out_cmds, sizeof(s_sleep_out_cmds) / sizeof(s_sleep_out_cmds[0])),
                        TAG, "退出睡眠命令失败");
    ESP_RETURN_ON_ERROR(esp_lcd_panel_io_tx_param(s_io, LCD_CMD_DISPON, NULL, 0), TAG, "开显示失败");

    // 7. 注册 PPA SRM 客户端（常规脏区直写 + 滑动期硬件直出合成）
    const ppa_client_config_t ppa_cfg = {
        .oper_type = PPA_OPERATION_SRM,
        .max_pending_trans_num = PPA_QUEUE_DEPTH,
    };
    s_ppa_idle = xSemaphoreCreateBinaryStatic(&s_ppa_idle_buf);
    ESP_RETURN_ON_ERROR(ppa_register_client(&ppa_cfg, &s_ppa), TAG, "注册 PPA SRM 失败");
    const ppa_event_callbacks_t ppa_cbs = { .on_trans_done = on_ppa_done };
    ESP_RETURN_ON_ERROR(ppa_client_register_event_callbacks(s_ppa, &ppa_cbs), TAG, "注册 PPA 完成回调失败");

    // 8. 启动自研零空转微秒级 LVGL 9 调度器 + DIRECT 模式显示
    ESP_RETURN_ON_ERROR(lvgl_scheduler_start(), TAG, "启动自研 LVGL 调度器失败");

    s_lv_buf = heap_caps_aligned_alloc(CACHE_ALIGN_BYTES, s_fb_bytes,
                                       MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
    ESP_RETURN_ON_FALSE(s_lv_buf != NULL, ESP_ERR_NO_MEM, TAG, "申请 LVGL 整屏 PSRAM 缓冲失败");
    memset(s_lv_buf, 0, s_fb_bytes);

    lv_display_t *disp = NULL;
    if (bsp_lvgl_lock(0)) {
        disp = lv_display_create((int32_t)BSP_LCD_H_RES, (int32_t)BSP_LCD_V_RES);
        if (disp != NULL) {
            lv_display_set_color_format(disp, LV_COLOR_FORMAT_RGB888);
            lv_display_set_buffers(disp, s_lv_buf, NULL, (uint32_t)s_fb_bytes, LV_DISPLAY_RENDER_MODE_DIRECT);
            lv_display_set_flush_cb(disp, lv_flush_cb);
            lv_display_add_event_cb(disp, refresh_begin, LV_EVENT_REFR_START, NULL);
            lv_display_add_event_cb(disp, swipe_invalidate_cb, LV_EVENT_INVALIDATE_AREA, NULL);
        }
        bsp_lvgl_unlock();
    }
    ESP_RETURN_ON_FALSE(disp != NULL, ESP_ERR_NO_MEM, TAG, "创建 LVGL 显示失败");

    // 9. 等 3 帧黑屏稳定后，硬件 550ms CIE 曲线优雅淡入背光
    vTaskDelay(pdMS_TO_TICKS(50));
    ESP_RETURN_ON_ERROR(bsp_display_fade_brightness(initial_brightness_pct, 550), TAG, "开启背光失败");

    ESP_LOGI(TAG, "自研原生 FL51277 引擎就绪：%ux%u RGB888, APLL=%.2fMHz (~60Hz), PPA 三缓冲直出(%s), 零依赖 LVGL9 调度, CIE 背光=%u%%",
             BSP_LCD_H_RES, BSP_LCD_V_RES, (double)apll_hz / 1e6,
             initial_rot180 ? "180°" : "0°", s_brightness);
    *out_disp = disp;
    return ESP_OK;
}
