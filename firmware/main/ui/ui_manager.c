// -*- coding: utf-8 -*-
// Monolith OS v4.0 无顶栏 60Hz 多模态主管理器
// 底部 5 模态 Dock：0=MON(内含 4 套表盘) | 1=AUD(声学频谱+Hi-Fi中控) | 2=GAL | 3=AI(状态灯塔) | 4=TKN(额度与Token账本)
// 零设置页：全部系统配置由 PC 端 Monolith Studio 统管；副屏专注展示与高频交互。

#include "ui_manager.h"
#include "ui_snapshot.h"
#include "bsp_display.h"
#include "bsp_touch.h"
#include "comm/usb_link.h"
#include "core/ai_store.h"
#include "core/audio_store.h"
#include "core/brightness_ctrl.h"
#include "core/telemetry_store.h"
#include "face_avionics.h"
#include "face_braun.h"
#include "face_matrix.h"
#include "face_swiss.h"
#include "mode_ai_beacon.h"
#include "mode_ai_stats.h"
#include "mode_audio.h"
#include "mode_gallery.h"
#include "widgets/ui_base.h"
#include "widgets/ui_dock.h"

#include <math.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "esp_check.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/portmacro.h"
#include "nvs.h"

#define UI_MODE_COUNT        UI_DOCK_COUNT
#define UI_WATCHFACE_COUNT   4
#define NVS_NAMESPACE        "subscreen"
#define NVS_KEY_FACE         "face_idx"
#define NVS_KEY_MODE         "mode_idx"
#define NVS_KEY_ACCENT       "accent"
#define NVS_KEY_CPU_ALERT    "cpu_alrt"
#define NVS_KEY_GPU_ALERT    "gpu_alrt"
#define NVS_KEY_ROT180       "rot180"
#define NVS_KEY_LIGHT        "light_th"
#define SAVE_DEBOUNCE_US     1500000LL
#define STATE_TX_DEBOUNCE_US 200000LL
#define OFFLINE_DIM_MS       30000U
#define OFFLINE_SLEEP_MS     180000U
#define OFFLINE_DIM_BL_PCT   8U
#define PIXEL_SHIFT_PERIOD   (10LL * 60LL * 1000000LL)

static const char *TAG = "ui_manager";
static const char *s_mode_labels[UI_MODE_COUNT] = UI_DOCK_LABELS;
static const char *s_face_names[UI_WATCHFACE_COUNT] = { "SWISS", "BRAUN", "MATRIX", "AVIONICS" };

static lv_display_t *s_disp = NULL;
static lv_obj_t *s_scr = NULL;
static lv_obj_t *s_top_accent_bar = NULL;
static lv_obj_t *s_tileview = NULL;
static ui_dock_t s_dock;
static lv_obj_t *s_tiles[UI_MODE_COUNT] = {0};
static lv_obj_t *s_tile_content[UI_MODE_COUNT] = {0};
static lv_obj_t *s_mon_faces[UI_WATCHFACE_COUNT] = {0};

// 滑动期三槽常驻整页 RGB888 快照缓存（左邻/当前/右邻，配合空闲预热 + PPA 硬件直出）
#define SNAP_SLOTS             3
#define SNAP_STRIDE            ((uint32_t)UI_SCREEN_W * 3U)
#define SNAP_BYTES             ((size_t)SNAP_STRIDE * (size_t)UI_CONTENT_H)
#define SNAP_CAPACITY          ((SNAP_BYTES + 127U) & ~(size_t)127U)
#define SNAP_PREWARM_IDLE_US   120000LL
#define SNAP_PREWARM_STEP_US   180000LL
#define SNAP_BAND_ROWS         128
static const int8_t dx_tbl[8] = {0, 1, 1, 0, -1, -1, -1, 0};
static const int8_t dy_tbl[8] = {0, 0, 1, 1, 1, 0, -1, -1};
static int s_warm_slot = -1;
static uint8_t s_warm_tile;
static int32_t s_warm_row;
static uint32_t s_checked_tiles;
static lv_timer_t *s_warm_timer;
static uint8_t *s_snap_mem[SNAP_SLOTS] = {0};
static lv_draw_buf_t s_snap_dbuf[SNAP_SLOTS] = {0};
static _Atomic int8_t s_snap_owner[SNAP_SLOTS] = { -1, -1, -1 };
static atomic_bool s_snap_stale[SNAP_SLOTS] = { false, false, false };
static uint8_t s_snap_shift[SNAP_SLOTS];
static lv_area_t s_snap_damage[SNAP_SLOTS];
static bool s_snap_pending[SNAP_SLOTS];
static int64_t s_snap_ts_us[SNAP_SLOTS] = { 0, 0, 0 };
static bool s_scrolling = false;
static bool s_instant_jump;
static int64_t s_scroll_idle_since_us = 0;
static int64_t s_last_scroll_end_us = 0;
static int64_t s_last_prewarm_us = 0;

static portMUX_TYPE s_perf_lock = portMUX_INITIALIZER_UNLOCKED;
static uint32_t s_perf_last_enter_us = 0;
static uint32_t s_perf_last_snap_us = 0;
static uint32_t s_perf_last_land_us = 0;
static uint32_t s_perf_prewarm_hits = 0;
static uint32_t s_perf_sync_misses = 0;

// iOS 级临界阻尼弹簧物理参数（拖动速度采样环 + 零断层初速度无缝继承）
#define DRAG_HIST_MAX  8
typedef struct {
    int64_t ts_us;
    int32_t val; // 与 lv_anim_t 坐标系一致：val = -scroll_x
} drag_sample_t;

typedef struct {
    float x0;       // start_value - end_value
    float v0;       // 初速度（px/s，与 anim 坐标系同号）
    float omega;    // 固有角频率（rad/s）
    float end_val;  // 目标值
    float dur_s;    // 动画时长（s）
    float tail_err; // x(dur_s) 残差，用 u^2 平滑归零（t=0 处一阶导为 0，不破坏初速度）
    bool  clamp_bounds;
} swipe_spring_t;

static drag_sample_t s_drag_hist[DRAG_HIST_MAX] = {0};
static uint8_t s_drag_hist_head = 0;
static uint8_t s_drag_hist_cnt = 0;
static swipe_spring_t s_spring = {0};

// USB OTA 全屏浮层
static lv_obj_t *s_ota_overlay = NULL;
static lv_obj_t *s_ota_pct_lbl = NULL;
static lv_obj_t *s_ota_status_lbl = NULL;
static lv_obj_t *s_ota_bar_fill = NULL;

static uint8_t s_cur_mode = 0;    // 0=MON, 1=AUD, 2=GAL, 3=PAD, 4=LIF
static uint8_t s_active_face = 0; // 0=SWISS, 1=BRAUN, 2=MATRIX, 3=AVIONICS
static bool s_face_dirty = false;
static int64_t s_face_dirty_us = 0;
static bool s_mode_dirty = false;
static int64_t s_mode_dirty_us = 0;
static bool s_theme_dirty = false;
static int64_t s_theme_dirty_us = 0;
static bool s_rot_dirty = false;
static bool s_rot180 = false;
static bool s_light_dirty = false;
static bool s_auto_slept = false;
static bool s_offline_dimmed = false;
static uint8_t s_pre_dim_mode = 0;
static bool s_state_tx_dirty = false;
static int64_t s_state_tx_since_us = 0;
static float s_alert_pulse_phase = 0.0f;
static lv_color_t s_accent_col = {0};

// 跨线程原子请求
static atomic_int s_req_face = -1;
static atomic_int s_req_mode = -1;
static atomic_int s_req_dim = -1;
static bool s_host_dim;
void ui_manager_request_dim(bool dim)
{
    atomic_store(&s_req_dim, dim);
    bsp_lvgl_wake(BSP_LVGL_EVT_USER);
}

static void apply_effective_brightness(void)
{
    uint8_t b = brightness_ctrl_get();
    (void)bsp_display_set_brightness(s_host_dim && b > 35 ? 35 : b);
}

static atomic_int s_req_bl = -1;
static atomic_int s_req_sleep = -1;
static atomic_int s_req_rot180 = -1;
static atomic_int s_req_light = -1;
static atomic_int s_req_lock = -1;
static atomic_int s_req_gal_slot = -1;
static atomic_bool s_req_theme_save = false;
static atomic_bool s_req_live_wake = false;

static portMUX_TYPE s_ota_ui_lock = portMUX_INITIALIZER_UNLOCKED;
static bool s_ota_ui_dirty = false;
static bool s_ota_ui_active = false;
static uint8_t s_ota_ui_pct = 0;
static char s_ota_ui_text[64] = {0};

static int64_t s_last_tick_us = 0;
static int64_t s_last_nvs_flush_us = 0;
static int64_t s_last_shift_us = 0;
static _Atomic uint8_t s_shift_step = 0;
static uint32_t s_last_bg_sync_ver = UINT32_MAX;
static uint32_t s_last_config_ver = UINT32_MAX;

static void send_framed_usb(const char *body)
{
    if (body == NULL || body[0] == '\0') {
        return;
    }
    uint8_t x = 0;
    for (const char *p = body; *p != '\0'; p++) {
        x ^= (uint8_t)(*p);
    }
    char frame[96];
    const int fn = snprintf(frame, sizeof(frame), "$%s*%02X\n", body, (unsigned)x);
    if (fn > 0 && fn < (int)sizeof(frame)) {
        usb_link_send(frame, (size_t)fn);
    }
}

static void on_touch_wake_cb(void)
{
    atomic_store(&s_req_sleep, 2); // Explicit touch, distinct from host wake.
    bsp_lvgl_wake(BSP_LVGL_EVT_USER);
}

static void on_audio_action_cb(const char *action_cmd)
{
    if (action_cmd == NULL || action_cmd[0] == '\0') {
        return;
    }
    char body[72];
    const int n = snprintf(body, sizeof(body), "ACT,%s", action_cmd);
    if (n > 0 && n < (int)sizeof(body)) {
        send_framed_usb(body);
    }
}

bool ui_manager_load_saved_rot180(void)
{
    nvs_handle_t h = 0;
    uint8_t val = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READONLY, &h) == ESP_OK) {
        (void)nvs_get_u8(h, NVS_KEY_ROT180, &val);
        nvs_close(h);
    }
    s_rot180 = (val != 0);
    return s_rot180;
}

static void flush_rot_if_dirty(void)
{
    if (!s_rot_dirty) return;
    s_rot_dirty = false;
    nvs_handle_t h = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_u8(h, NVS_KEY_ROT180, s_rot180 ? 1U : 0U);
        nvs_commit(h);
        nvs_close(h);
    }
}

static void load_saved_light_theme(void)
{
    nvs_handle_t h = 0;
    uint8_t val = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READONLY, &h) == ESP_OK) {
        (void)nvs_get_u8(h, NVS_KEY_LIGHT, &val);
        nvs_close(h);
    }
    ui_theme_set_light(val != 0);
}

static void flush_light_if_dirty(void)
{
    if (!s_light_dirty) return;
    s_light_dirty = false;
    nvs_handle_t h = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_u8(h, NVS_KEY_LIGHT, ui_theme_is_light() ? 1U : 0U);
        nvs_commit(h);
        nvs_close(h);
    }
}

static void load_saved_theme(void)
{
    nvs_handle_t h = 0;
    uint32_t accent = TELEMETRY_DEFAULT_ACCENT;
    uint8_t ca = TELEMETRY_DEFAULT_ALERT;
    uint8_t ga = TELEMETRY_DEFAULT_ALERT;
    if (nvs_open(NVS_NAMESPACE, NVS_READONLY, &h) == ESP_OK) {
        uint32_t saved_acc = 0;
        if (nvs_get_u32(h, NVS_KEY_ACCENT, &saved_acc) == ESP_OK) {
            accent = saved_acc & 0x00FFFFFFU;
        }
        uint8_t saved_ca = 0;
        if (nvs_get_u8(h, NVS_KEY_CPU_ALERT, &saved_ca) == ESP_OK && saved_ca >= 60 && saved_ca <= 100) {
            ca = saved_ca;
        }
        uint8_t saved_ga = 0;
        if (nvs_get_u8(h, NVS_KEY_GPU_ALERT, &saved_ga) == ESP_OK && saved_ga >= 60 && saved_ga <= 100) {
            ga = saved_ga;
        }
        nvs_close(h);
    }
    telemetry_store_set_theme(accent, ca, ga);
    s_accent_col = ui_accent_color(accent);
}

static void flush_theme_if_dirty(int64_t now_us, const telemetry_snapshot_t *snap)
{
    if (!s_theme_dirty || (now_us - s_theme_dirty_us < SAVE_DEBOUNCE_US)) return;
    s_theme_dirty = false;
    nvs_handle_t h = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_u32(h, NVS_KEY_ACCENT, snap->accent_rgb & 0x00FFFFFFU);
        nvs_set_u8(h, NVS_KEY_CPU_ALERT, snap->cpu_alert_c);
        nvs_set_u8(h, NVS_KEY_GPU_ALERT, snap->gpu_alert_c);
        nvs_commit(h);
        nvs_close(h);
    }
}

static uint8_t load_saved_u8(const char *key, uint8_t limit)
{
    nvs_handle_t h = 0;
    uint8_t val = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READONLY, &h) == ESP_OK) {
        if (nvs_get_u8(h, key, &val) != ESP_OK || val >= limit) {
            val = 0;
        }
        nvs_close(h);
    }
    return val;
}

static void flush_face_and_mode_if_dirty(int64_t now_us)
{
    const bool save_face = s_face_dirty && (now_us - s_face_dirty_us >= SAVE_DEBOUNCE_US);
    const bool save_mode = s_mode_dirty && (now_us - s_mode_dirty_us >= SAVE_DEBOUNCE_US);
    if (!save_face && !save_mode) return;

    nvs_handle_t h = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READWRITE, &h) == ESP_OK) {
        if (save_face) {
            s_face_dirty = false;
            nvs_set_u8(h, NVS_KEY_FACE, s_active_face);
            ESP_LOGI(TAG, "监控表盘 %s 已保存到 NVS", s_face_names[s_active_face]);
        }
        if (save_mode) {
            s_mode_dirty = false;
            nvs_set_u8(h, NVS_KEY_MODE, s_cur_mode);
            ESP_LOGI(TAG, "当前模态 %s 已保存到 NVS", s_mode_labels[s_cur_mode]);
        }
        nvs_commit(h);
        nvs_close(h);
    }
}

static void schedule_state_tx(void)
{
    s_state_tx_dirty = true;
    s_state_tx_since_us = esp_timer_get_time();
}

static void flush_state_tx_if_dirty(int64_t now_us)
{
    if (!s_state_tx_dirty || (now_us - s_state_tx_since_us < STATE_TX_DEBOUNCE_US)) {
        return;
    }
    s_state_tx_dirty = false;
    char body[56];
    const int n = snprintf(body, sizeof(body), "STATE,%u,%u,%u,%u,%u",
                           (unsigned)s_active_face,
                           (unsigned)brightness_ctrl_get(),
                           ui_theme_is_light() ? 1U : 0U,
                           s_rot180 ? 1U : 0U,
                           (unsigned)s_cur_mode);
    if (n > 0 && n < (int)sizeof(body)) {
        send_framed_usb(body);
    }
}

static void apply_rot180_in_lvgl(bool rot180)
{
    if (rot180 == s_rot180) return;
    s_rot180 = rot180;
    s_rot_dirty = true;
    bsp_display_set_rotation_180(rot180);
    bsp_touch_set_rotation_180(rot180);
    if (s_scr != NULL) {
        lv_obj_invalidate(s_scr);
    }
}

static void exit_scroll_snapshot_mode_ex(bool allow_seamless);
static void exit_scroll_snapshot_mode(void);
static void invalidate_tile_snapshot(int tile_idx, bool drop_owner);
static void jump_to_mode(uint8_t mode_idx, lv_anim_enable_t anim, bool mark_dirty);

static void restore_from_offline_dim(void)
{
    if (!s_offline_dimmed) return;
    s_offline_dimmed = false;
    apply_effective_brightness();
    if (s_pre_dim_mode < UI_MODE_COUNT && s_cur_mode != s_pre_dim_mode) {
        jump_to_mode(s_pre_dim_mode, LV_ANIM_OFF, false);
    }
}

static void apply_sleep_in_lvgl(bool sleep, bool is_auto)
{
    if (sleep) {
        exit_scroll_snapshot_mode();
        s_auto_slept = is_auto;
        bsp_touch_set_sleep_intercept(true, on_touch_wake_cb);
        (void)bsp_display_set_sleep(true);
    } else {
        s_auto_slept = false;
        bsp_touch_set_sleep_intercept(false, NULL);
        (void)bsp_display_set_sleep(false);
        restore_from_offline_dim();
        if (s_scr != NULL) {
            lv_obj_invalidate(s_scr);
        }
    }
}

static void update_active_mon_face(const telemetry_snapshot_t *snap);

static void apply_mon_face_visibility(uint8_t face_idx, bool mark_dirty)
{
    if (face_idx >= UI_WATCHFACE_COUNT) return;
    const bool changed = face_idx != s_active_face;
    if (mark_dirty && changed) {
        s_face_dirty = true;
        s_face_dirty_us = esp_timer_get_time();
    }
    s_active_face = face_idx;
    for (uint8_t i = 0; i < UI_WATCHFACE_COUNT; i++) {
        if (s_mon_faces[i] == NULL) continue;
        if (i == face_idx) {
            lv_obj_clear_flag(s_mon_faces[i], LV_OBJ_FLAG_HIDDEN);
        } else {
            lv_obj_add_flag(s_mon_faces[i], LV_OBJ_FLAG_HIDDEN);
        }
    }
    if (changed) {
        // 隐藏表盘无需每秒排版，在重新显示或被滑动快照捕获之前补齐数据。
        telemetry_snapshot_t snap;
        telemetry_store_get_snapshot(&snap);
        update_active_mon_face(&snap);
        invalidate_tile_snapshot(0, false);
    }
}

static void update_nav_indicators(uint8_t mode_idx, bool mark_dirty)
{
    if (mark_dirty && mode_idx != s_cur_mode) {
        s_mode_dirty = true;
        s_mode_dirty_us = esp_timer_get_time();
    }
    s_cur_mode = mode_idx;
    ui_dock_select(&s_dock, mode_idx, s_accent_col);
}

static bool snap_cache_ready(void)
{
    return s_snap_mem[0] != NULL && s_snap_mem[1] != NULL;
}

static void cancel_prewarm(void)
{
    s_warm_slot = -1;
    if (s_warm_timer) lv_timer_pause(s_warm_timer);
}

static void invalidate_tile_snapshot(int tile_idx, bool drop_owner)
{
    if (tile_idx < 0 || tile_idx == s_warm_tile) cancel_prewarm();
    for (int k = 0; k < SNAP_SLOTS; k++) {
        if (tile_idx < 0 || s_snap_owner[k] == (int8_t)tile_idx) {
            if (drop_owner) {
                s_snap_owner[k] = -1;
                s_snap_shift[k] = 0;
                s_snap_ts_us[k] = 0;
            }
            s_snap_stale[k] = true;
        }
    }
}

static int find_tile_snapshot_slot(uint8_t tile_idx)
{
    for (int k = 0; k < SNAP_SLOTS; k++) {
        if (s_snap_owner[k] == (int8_t)tile_idx && s_snap_mem[k] != NULL) {
            return k;
        }
    }
    return -1;
}

static int pick_evict_slot(int keep_a, int keep_b)
{
    for (int k = 0; k < SNAP_SLOTS; k++) {
        if (s_snap_mem[k] != NULL && s_snap_owner[k] < 0) {
            return k;
        }
    }
    int best = -1;
    int best_dist = -1;
    int64_t best_ts = INT64_MAX;
    for (int k = 0; k < SNAP_SLOTS; k++) {
        if (s_snap_mem[k] == NULL) continue;
        const int owner = (int)s_snap_owner[k];
        if (owner == keep_a || owner == keep_b) continue;
        int dist = owner - (int)s_cur_mode;
        if (dist < 0) dist = -dist;
        if (best < 0 || dist > best_dist || (dist == best_dist && s_snap_ts_us[k] < best_ts)) {
            best = k;
            best_dist = dist;
            best_ts = s_snap_ts_us[k];
        }
    }
    if (best >= 0) return best;
    return (s_snap_owner[0] == keep_a && s_snap_mem[1] != NULL) ? 1 : 0;
}

static void init_scroll_snapshots(void)
{
    for (int i = 0; i < SNAP_SLOTS; i++) {
        if (s_snap_mem[i] == NULL) {
            s_snap_mem[i] = (uint8_t *)heap_caps_aligned_alloc(
                128, SNAP_CAPACITY, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
            if (s_snap_mem[i] != NULL) {
                lv_draw_buf_init(&s_snap_dbuf[i], UI_SCREEN_W, UI_CONTENT_H,
                                 LV_COLOR_FORMAT_RGB888, SNAP_STRIDE,
                                 s_snap_mem[i], (uint32_t)SNAP_BYTES);
                lv_draw_buf_set_flag(&s_snap_dbuf[i], LV_IMAGE_FLAGS_MODIFIABLE);
            } else {
                ESP_LOGW(TAG, "滑动快照缓冲[%d] 申请失败，将自动回退实时渲染", i);
            }
        }
        s_snap_owner[i] = -1;
        s_snap_stale[i] = false;
        s_snap_shift[i] = 0;
        s_snap_ts_us[i] = 0;
    }
}

static void exit_scroll_snapshot_mode_ex(bool allow_seamless)
{
    if (!s_scrolling) return;
    const int64_t t0 = esp_timer_get_time();

    bool seamless_ok = false;
    int landed_tile = (int)s_cur_mode;
    int landed_slot = -1;
    if (allow_seamless && s_disp != NULL && s_tileview != NULL) {
        const int32_t sx = lv_obj_get_scroll_x(s_tileview);
        if (sx >= 0 && (sx % UI_SCREEN_W) == 0) {
            const int idx = (int)(sx / UI_SCREEN_W);
            if (idx >= 0 && idx < (int)UI_MODE_COUNT) {
                landed_tile = idx;
                landed_slot = find_tile_snapshot_slot((uint8_t)idx);
                if (landed_slot >= 0 && s_snap_stale[landed_slot]) landed_slot = -1;
            }
        }
    }

    if (landed_slot >= 0) {
        const esp_err_t r = bsp_display_finish_swipe_seamless(
            s_snap_mem[landed_slot], SNAP_CAPACITY,
            UI_HEADER_H, UI_CONTENT_H, LV_MAX(0, UI_ACCENT_H - UI_HEADER_H));
        if (r == ESP_OK) {
            seamless_ok = true;
            s_shift_step = s_snap_shift[landed_slot];
            ui_snapshot_reveal(s_tileview, s_tile_content, UI_MODE_COUNT,
                               dx_tbl[s_shift_step], UI_HEADER_H + dy_tbl[s_shift_step]);
            if (s_snap_pending[landed_slot]) {
                lv_obj_invalidate_area(s_scr, &s_snap_damage[landed_slot]);
            }
            // 光带保证静态页面也能发出首次提交。
            if (s_top_accent_bar != NULL) {
                lv_obj_invalidate(s_top_accent_bar);
            }
            // 仅将当前落位页标旧（恢复实时刷新），保留原页快照实现连续反向瞬滑零卡顿
            s_snap_stale[landed_slot] = true;
        }
    }

    if (!seamless_ok) {
        bsp_display_clear_swipe_frame();
        for (uint8_t i = 0; i < UI_MODE_COUNT; i++) {
            if (s_tile_content[i] != NULL) {
                lv_obj_clear_flag(s_tile_content[i], LV_OBJ_FLAG_HIDDEN);
            }
        }
        invalidate_tile_snapshot(-1, !allow_seamless);
        if (s_scr != NULL) lv_obj_invalidate(s_scr);
    }

    const int64_t now = esp_timer_get_time();
    s_scrolling = false;
    s_scroll_idle_since_us = 0;
    s_last_scroll_end_us = now;
    s_drag_hist_cnt = 0;
    portENTER_CRITICAL(&s_perf_lock);
    s_perf_last_land_us = (uint32_t)(now - t0);
    portEXIT_CRITICAL(&s_perf_lock);
    if (seamless_ok && landed_tile != (int)s_cur_mode) {
        update_nav_indicators((uint8_t)landed_tile, false);
    }
    bsp_lvgl_wake(BSP_LVGL_EVT_USER);
}

static void exit_scroll_snapshot_mode(void)
{
    exit_scroll_snapshot_mode_ex(false);
}

static const uint8_t *capture_tile_into_slot(int slot, uint8_t tile_idx,
                                             bool allow_fast_lv_copy)
{
    if (slot < 0 || slot >= SNAP_SLOTS || s_snap_mem[slot] == NULL ||
        tile_idx >= UI_MODE_COUNT || s_tile_content[tile_idx] == NULL) {
        return NULL;
    }

    const int64_t t0 = esp_timer_get_time();
    bool captured = false;
    bool used_fast_ppa = false;

    // 取消 s_shift_step == 0 限制：所有 8 种防烧屏微移状态下均走 PPA 快速抓取
    if (allow_fast_lv_copy && tile_idx == s_cur_mode && s_tileview != NULL &&
        lv_obj_get_scroll_x(s_tileview) == (int32_t)tile_idx * UI_SCREEN_W) {
        captured = (bsp_display_capture_lv_region(s_snap_mem[slot], SNAP_CAPACITY,
                                                  UI_HEADER_H, UI_CONTENT_H) == ESP_OK);
        if (captured) {
            used_fast_ppa = true;
        }
    }

    if (!captured) {
        const bool was_hidden = lv_obj_has_flag(s_tile_content[tile_idx], LV_OBJ_FLAG_HIDDEN);
        if (was_hidden && s_disp != NULL) {
            lv_display_enable_invalidation(s_disp, false);
            lv_obj_clear_flag(s_tile_content[tile_idx], LV_OBJ_FLAG_HIDDEN);
            lv_display_enable_invalidation(s_disp, true);
        } else if (was_hidden) {
            lv_obj_clear_flag(s_tile_content[tile_idx], LV_OBJ_FLAG_HIDDEN);
        }
        captured = (lv_snapshot_take_to_draw_buf(s_tile_content[tile_idx],
                                                 LV_COLOR_FORMAT_RGB888,
                                                 &s_snap_dbuf[slot]) == LV_RESULT_OK);
        if ((was_hidden || s_scrolling) && s_disp != NULL) {
            lv_display_enable_invalidation(s_disp, false);
            lv_obj_add_flag(s_tile_content[tile_idx], LV_OBJ_FLAG_HIDDEN);
            lv_display_enable_invalidation(s_disp, true);
        } else if (was_hidden || s_scrolling) {
            lv_obj_add_flag(s_tile_content[tile_idx], LV_OBJ_FLAG_HIDDEN);
        }
    }

    if (!captured) {
        s_snap_owner[slot] = -1;
        s_snap_stale[slot] = true;
        s_snap_shift[slot] = 0;
        return NULL;
    }

    const int64_t now = esp_timer_get_time();
    // ESP-IDF PPA SRM 提交时已对输入行做 C2M，无需再次回写整个快照。
    s_snap_owner[slot] = (int8_t)tile_idx;
    s_snap_stale[slot] = false;
    s_snap_shift[slot] = used_fast_ppa ? s_shift_step : 0;
    s_snap_pending[slot] = used_fast_ppa && ui_snapshot_damage(s_disp,
        LV_MAX(UI_HEADER_H, UI_ACCENT_H), UI_HEADER_H + UI_CONTENT_H, &s_snap_damage[slot]);
    s_snap_ts_us[slot] = now;

    portENTER_CRITICAL(&s_perf_lock);
    s_perf_last_snap_us = (uint32_t)(now - t0);
    portEXIT_CRITICAL(&s_perf_lock);
    return s_snap_mem[slot];
}

static const uint8_t *ensure_tile_snapshot(uint8_t tile_idx, int keep_other_tile,
                                           bool allow_fast_lv_copy, bool force_refresh)
{
    if (tile_idx >= UI_MODE_COUNT ||
        s_tile_content[tile_idx] == NULL ||
        !snap_cache_ready()) {
        return NULL;
    }

    int slot = find_tile_snapshot_slot(tile_idx);
    const bool hit = slot >= 0 && !force_refresh && !s_snap_stale[slot];
    const uint32_t bit = 1U << tile_idx;
    if (!force_refresh && !(s_checked_tiles & bit)) {
        s_checked_tiles |= bit;
        portENTER_CRITICAL(&s_perf_lock);
        if (hit) s_perf_prewarm_hits++;
        else s_perf_sync_misses++;
        portEXIT_CRITICAL(&s_perf_lock);
    }
    if (hit) return s_snap_mem[slot];

    if (slot < 0) {
        slot = pick_evict_slot(keep_other_tile, (int)s_cur_mode);
    }
    return capture_tile_into_slot(slot, tile_idx, allow_fast_lv_copy);
}

// A cached image and its offscreen LVGL tree form one revision. Freeze
// both until landing, then let the active page apply the latest model once.
// This preserves the widget diff against the pixels actually restored.
static bool page_frozen(uint8_t tile)
{
    if (s_warm_slot >= 0 && s_warm_tile == tile) return true;
    const int slot = find_tile_snapshot_slot(tile);
    return slot >= 0 && !s_snap_stale[slot];
}

static bool warm_allowed(void)
{
    if (s_scrolling || bsp_display_is_sleeping() ||
        (s_ota_overlay && !lv_obj_has_flag(s_ota_overlay, LV_OBJ_FLAG_HIDDEN))) return false;
    for (lv_indev_t *in = lv_indev_get_next(NULL); in; in = lv_indev_get_next(in)) {
        if (lv_indev_get_type(in) == LV_INDEV_TYPE_POINTER &&
            lv_indev_get_state(in) == LV_INDEV_STATE_PRESSED) return false;
    }
    return true;
}

static void prewarm_band(lv_timer_t *timer)
{
    (void)timer;
    if (s_warm_slot < 0) return;
    if (!warm_allowed() || abs((int)s_cur_mode - s_warm_tile) != 1) {
        cancel_prewarm();
        return;
    }
    const int slot = s_warm_slot;
    if (!ui_snapshot_band(s_tile_content[s_warm_tile], &s_snap_dbuf[slot],
                          s_warm_row, SNAP_BAND_ROWS)) {
        cancel_prewarm();
        return;
    }
    s_warm_row += SNAP_BAND_ROWS;
    if (s_warm_row < UI_CONTENT_H) return;
    // A partially rendered slot is never visible to the compositor.
    s_snap_owner[slot] = (int8_t)s_warm_tile;
    s_snap_shift[slot] = 0;
    s_snap_pending[slot] = false;
    s_snap_stale[slot] = false;
    s_snap_ts_us[slot] = s_last_prewarm_us = esp_timer_get_time();
    cancel_prewarm();
}

static void prewarm_adjacent_snapshots(int64_t now)
{
    if (!s_warm_timer || s_warm_slot >= 0 || !snap_cache_ready() || !s_snap_mem[2] ||
        now - s_last_scroll_end_us < SNAP_PREWARM_IDLE_US ||
        now - s_last_prewarm_us < SNAP_PREWARM_STEP_US || !warm_allowed()) return;
    for (int dir = 1; dir >= -1; dir -= 2) {
        const int nb = (int)s_cur_mode + dir;
        if (nb < 0 || nb >= (int)UI_MODE_COUNT || page_frozen(nb)) continue;
        int slot = find_tile_snapshot_slot(nb);
        if (slot < 0) slot = pick_evict_slot(s_cur_mode, (int)s_cur_mode - dir);
        if (slot < 0) return;
        s_snap_owner[slot] = -1;
        s_warm_tile = (uint8_t)nb;
        s_warm_slot = slot;
        s_warm_row = 0;
        s_last_prewarm_us = now;
        lv_timer_resume(s_warm_timer);
        break;
    }
}

static void present_swipe(const uint8_t *left, const uint8_t *right, int32_t split)
{
    bsp_display_set_swipe_frame(left, right, split, UI_HEADER_H, UI_CONTENT_H,
                                LV_MAX(0, UI_ACCENT_H - UI_HEADER_H));
}

static void drag_hist_push(int64_t ts_us, int32_t val)
{
    if (s_drag_hist_cnt > 0) {
        const uint8_t prev = (uint8_t)((s_drag_hist_head + DRAG_HIST_MAX - 1U) % DRAG_HIST_MAX);
        if (ts_us <= s_drag_hist[prev].ts_us) {
            s_drag_hist[prev].val = val;
            return;
        }
    }
    s_drag_hist[s_drag_hist_head].ts_us = ts_us;
    s_drag_hist[s_drag_hist_head].val = val;
    s_drag_hist_head = (uint8_t)((s_drag_hist_head + 1U) % DRAG_HIST_MAX);
    if (s_drag_hist_cnt < DRAG_HIST_MAX) {
        s_drag_hist_cnt++;
    }
}

static float drag_hist_velocity_px_s(int64_t now_us)
{
    if (s_drag_hist_cnt < 2) {
        return 0.0f;
    }
    uint8_t newest_idx = (uint8_t)((s_drag_hist_head + DRAG_HIST_MAX - 1U) % DRAG_HIST_MAX);
    uint8_t avail = s_drag_hist_cnt;
    drag_sample_t newest = s_drag_hist[newest_idx];
    // 超过 70ms 无拖动（例如手指悬停停住或底部 Dock 按钮触发），初速度归零
    if ((now_us - newest.ts_us) > 70000LL) {
        return 0.0f;
    }

    // 电容屏指腹抬离去噪：离屏最后 <16ms 若瞬时速度骤降至前一段的 35% 以下，跳过该抬手减速尾点
    if (avail >= 3) {
        const uint8_t p1_idx = (uint8_t)((newest_idx + DRAG_HIST_MAX - 1U) % DRAG_HIST_MAX);
        const uint8_t p2_idx = (uint8_t)((newest_idx + DRAG_HIST_MAX - 2U) % DRAG_HIST_MAX);
        const int64_t dt_last = newest.ts_us - s_drag_hist[p1_idx].ts_us;
        const int64_t dt_prev = s_drag_hist[p1_idx].ts_us - s_drag_hist[p2_idx].ts_us;
        if (dt_last > 0 && dt_last <= 16000LL && dt_prev >= 2000LL && dt_prev <= 40000LL) {
            const float v_last = fabsf((float)(newest.val - s_drag_hist[p1_idx].val)) * 1e6f / (float)dt_last;
            const float v_prev = fabsf((float)(s_drag_hist[p1_idx].val - s_drag_hist[p2_idx].val)) * 1e6f / (float)dt_prev;
            if (v_prev > 250.0f && v_last < v_prev * 0.35f) {
                newest_idx = p1_idx;
                newest = s_drag_hist[newest_idx];
                avail--;
            }
        }
    }

    // 优先在 20~65ms 窗口内取参考点，既滤除单帧微抖，又完整保留甩屏瞬时速度
    int ref_idx = -1;
    for (uint8_t k = 1; k < avail; k++) {
        const uint8_t idx = (uint8_t)((newest_idx + DRAG_HIST_MAX - k) % DRAG_HIST_MAX);
        const int64_t dt = newest.ts_us - s_drag_hist[idx].ts_us;
        if (dt > 85000LL) break;
        ref_idx = (int)idx;
        if (dt >= 24000LL) break;
    }
    if (ref_idx < 0) {
        return 0.0f;
    }

    const int64_t dt = newest.ts_us - s_drag_hist[ref_idx].ts_us;
    if (dt < 2000LL) {
        return 0.0f;
    }
    float v = (float)(newest.val - s_drag_hist[ref_idx].val) * 1000000.0f / (float)dt;
    if (v > 7500.0f) v = 7500.0f;
    if (v < -7500.0f) v = -7500.0f;
    return v;
}

static int32_t spring_scroll_path_cb(const lv_anim_t *a)
{
    if (a->duration <= 0 || a->act_time >= a->duration) {
        return a->end_value;
    }
    if (a->act_time <= 0) {
        return a->start_value;
    }
    const float t = (float)a->act_time * 0.001f;
    const float u = (float)a->act_time / (float)a->duration;
    const float w = s_spring.omega;
    const float x = expf(-w * t) * (s_spring.x0 + (s_spring.v0 + w * s_spring.x0) * t);
    const float val = s_spring.end_val + x - (u * u * s_spring.tail_err);
    int32_t res = (int32_t)lroundf(val);
    if (s_spring.clamp_bounds) {
        const int32_t lo = LV_MIN(a->start_value, a->end_value);
        const int32_t hi = LV_MAX(a->start_value, a->end_value);
        res = LV_CLAMP(lo, res, hi);
    }
    return res;
}

static void configure_spring_scroll_anim(lv_anim_t *a)
{
    if (a == NULL) return;
    const int64_t now = esp_timer_get_time();
    const float x0 = (float)(a->start_value - a->end_value);
    const float dist = fabsf(x0);
    if (dist < 1.0f) {
        s_drag_hist_cnt = 0;
        lv_anim_set_duration(a, 1);
        return;
    }

    float v0 = drag_hist_velocity_px_s(now);
    s_drag_hist_cnt = 0; // 单次消费，防止后续按钮切页复用旧手势速度

    // 对标 iOS SpringBoard / UIScrollView 分页（response≈0.30s, ζ=1.0 临界阻尼）与 Android ViewPager2：
    // 基础角频率 20 rad/s（~240ms 干脆落位），快甩时自适应提频至 42 rad/s（最快 105ms 极速切屏），
    // 不强行砍初速度、不拖长尾、不穿页过冲
    float omega = 20.0f;
    bool clamp_bounds = true;
    const float abs_v = fabsf(v0);
    if (v0 * x0 < 0.0f) {
        if (abs_v > 800.0f) {
            omega += (abs_v - 800.0f) * 0.004f;
        }
        const float need_w = abs_v / fmaxf(dist, 40.0f);
        if (need_w > omega) {
            omega = need_w;
        }
        if (omega > 42.0f) {
            omega = 42.0f;
        }
        const float max_v = omega * dist;
        if (abs_v > max_v) {
            v0 = (v0 > 0.0f) ? max_v : -max_v;
        }
    } else if (v0 * x0 > 0.0f) {
        const float max_rev = 420.0f;
        if (abs_v > max_rev) {
            v0 = (v0 > 0.0f) ? max_rev : -max_rev;
        }
        clamp_bounds = false;
    }

    float dur_s = 4.6f / omega;
    if (dur_s < 0.105f) dur_s = 0.105f;
    if (dur_s > 0.250f) dur_s = 0.250f;

    const float tail = expf(-omega * dur_s) * (x0 + (v0 + omega * x0) * dur_s);
    s_spring.x0 = x0;
    s_spring.v0 = v0;
    s_spring.omega = omega;
    s_spring.end_val = (float)a->end_value;
    s_spring.dur_s = dur_s;
    s_spring.tail_err = tail;
    s_spring.clamp_bounds = clamp_bounds;

    lv_anim_set_duration(a, (uint32_t)lroundf(dur_s * 1000.0f));
    lv_anim_set_path_cb(a, spring_scroll_path_cb);
}

static void enter_scroll_hw_mode(void)
{
    if (s_instant_jump || s_scrolling || !snap_cache_ready() ||
        bsp_display_is_sleeping() || (s_ota_overlay && !lv_obj_has_flag(s_ota_overlay, LV_OBJ_FLAG_HIDDEN))) {
        return;
    }
    const int64_t t0 = esp_timer_get_time();
    s_scroll_idle_since_us = 0;
    s_drag_hist_cnt = 0;

    cancel_prewarm();
    s_checked_tiles = 1U << s_cur_mode;
    bsp_display_mark_swipe_start(t0);
    // 当前页总以 PPA 从实时画布抓取，保证起滑首帧所见即所得
    const uint8_t *cur_buf = ensure_tile_snapshot(s_cur_mode, -1, true, true);
    if (cur_buf == NULL) return;
    s_scrolling = true;
    // 先接管失效区域，再在禁用失效下隐藏实时控件，避免清空整块画布。
    present_swipe(cur_buf, cur_buf, 0);
    if (s_disp != NULL) {
        lv_display_enable_invalidation(s_disp, false);
    }
    for (uint8_t i = 0; i < UI_MODE_COUNT; i++) {
        if (s_tile_content[i] != NULL) {
            lv_obj_add_flag(s_tile_content[i], LV_OBJ_FLAG_HIDDEN);
        }
    }
    if (s_disp != NULL) {
        lv_display_enable_invalidation(s_disp, true);
    }
    portENTER_CRITICAL(&s_perf_lock);
    s_perf_last_enter_us = (uint32_t)(esp_timer_get_time() - t0);
    portEXIT_CRITICAL(&s_perf_lock);
}

static void on_tileview_scroll_begin(lv_event_t *e)
{
    lv_anim_t *a = (lv_anim_t *)lv_event_get_param(e);
    enter_scroll_hw_mode();
    if (a != NULL && !s_instant_jump) {
        configure_spring_scroll_anim(a);
    }
}

static void on_tileview_scroll(lv_event_t *e)
{
    (void)e;
    if (!s_scrolling) {
        enter_scroll_hw_mode();
        if (!s_scrolling) {
            return;
        }
    }

    int32_t sx = lv_obj_get_scroll_x(s_tileview);
    const int32_t max_x = (int32_t)(UI_MODE_COUNT - 1U) * UI_SCREEN_W;
    if (sx < 0) sx = 0;
    if (sx > max_x) sx = max_x;

    // 仅在手指实时拖动期间采集轨迹速度（供松手瞬间临界阻尼弹簧无缝继承初速度）
    lv_indev_t *in = lv_indev_active();
    if (in != NULL && lv_indev_get_state(in) == LV_INDEV_STATE_PRESSED) {
        drag_hist_push(esp_timer_get_time(), -sx);
    }

    int32_t t0 = sx / UI_SCREEN_W;
    int32_t split_x = sx % UI_SCREEN_W;
    int32_t t1 = (split_x > 0 && t0 + 1 < (int32_t)UI_MODE_COUNT) ? (t0 + 1) : t0;

    const uint8_t *left_buf = ensure_tile_snapshot((uint8_t)t0, (int)t1, false, false);
    const uint8_t *right_buf = (t1 != t0) ? ensure_tile_snapshot((uint8_t)t1, (int)t0, false, false) : left_buf;
    if (left_buf != NULL && right_buf != NULL) {
        present_swipe(left_buf, right_buf, split_x);
        lv_obj_invalidate(s_top_accent_bar);
    } else {
        // 槽位可能已被覆盖。禁止继续引用旧快照。
        exit_scroll_snapshot_mode_ex(false);
    }
}

static void on_tileview_scroll_end(lv_event_t *e)
{
    (void)e;
    // 1. 滑行中途若手指再次按住接管，不得退出硬件滑动模式
    lv_indev_t *in = lv_indev_active();
    if (in != NULL && lv_indev_get_state(in) == LV_INDEV_STATE_PRESSED) {
        return;
    }
    // 2. 手指抬起瞬间，LVGL 在刚启动翻页/回弹动画 scroll_x_anim 后会先发一次
    //    “手势输入结束”的 SCROLL_END（此时 scroll_end.x != scroll_x）；
    //    必须继续保持 PPA 硬件直出，直到动画真正跑完落位的第二次 SCROLL_END 再无缝落地！
    if (s_tileview != NULL) {
        lv_point_t end = {0};
        lv_obj_get_scroll_end(s_tileview, &end);
        if (end.x != lv_obj_get_scroll_x(s_tileview)) {
            return;
        }
    }
    exit_scroll_snapshot_mode_ex(true);
}

static void jump_to_mode(uint8_t mode_idx, lv_anim_enable_t anim, bool mark_dirty)
{
    if (mode_idx >= UI_MODE_COUNT) return;
    cancel_prewarm();
    const int diff = (int)mode_idx - (int)s_cur_mode;
    const int abs_diff = (diff < 0) ? -diff : diff;

    if (anim == LV_ANIM_ON && abs_diff == 1) {
        // 相邻模态提前准备双页快照，优先命中空闲预热缓存
        enter_scroll_hw_mode();
        if (s_scrolling) {
            const uint8_t left_t = (mode_idx < s_cur_mode) ? mode_idx : s_cur_mode;
            const uint8_t right_t = (mode_idx < s_cur_mode) ? s_cur_mode : mode_idx;
            const uint8_t *lb = ensure_tile_snapshot(left_t, (int)right_t, false, false);
            const uint8_t *rb = ensure_tile_snapshot(right_t, (int)left_t, false, false);
            if (lb != NULL && rb != NULL) {
                const int32_t init_split = (mode_idx < s_cur_mode) ? (UI_SCREEN_W - 1) : 0;
                present_swipe(lb, rb, init_split);
            } else {
                exit_scroll_snapshot_mode_ex(false);
            }
        }
        lv_tileview_set_tile_by_index(s_tileview, mode_idx, 0, LV_ANIM_ON);
    } else {
        // 跨多页或瞬切直接落位，不拖着中间无关页横穿整屏
        exit_scroll_snapshot_mode_ex(false);
        invalidate_tile_snapshot(mode_idx, false);
        s_instant_jump = true;
        lv_tileview_set_tile_by_index(s_tileview, mode_idx, 0, LV_ANIM_OFF);
        s_instant_jump = false;
    }
    update_nav_indicators(mode_idx, mark_dirty);
}

static void on_tile_changed(lv_event_t *e)
{
    (void)e;
    lv_obj_t *active = lv_tileview_get_tile_active(s_tileview);
    for (uint8_t i = 0; i < UI_MODE_COUNT; i++) {
        if (s_tiles[i] == active) {
            const uint8_t prev = s_cur_mode;
            update_nav_indicators(i, true);
            if (i != prev) {
                schedule_state_tx();
            }
            break;
        }
    }
}

static void on_nav_btn_clicked(lv_event_t *e)
{
    const uint8_t idx = (uint8_t)(uintptr_t)lv_event_get_user_data(e);
    if (idx == 0 && s_cur_mode == 0) {
        // 已处于 MON 模态时再次点按 MON，便捷顺手轮切 4 套表盘并同步回电脑 Studio
        const uint8_t next_face = (uint8_t)((s_active_face + 1U) % UI_WATCHFACE_COUNT);
        apply_mon_face_visibility(next_face, true);
        schedule_state_tx();
        return;
    }
    const uint8_t prev = s_cur_mode;
    jump_to_mode(idx, LV_ANIM_ON, true);
    if (idx != prev) {
        schedule_state_tx();
    }
}

static void populate_all_modes(void)
{
    for (uint8_t i = 0; i < UI_MODE_COUNT; i++) {
        lv_obj_set_style_bg_color(s_tiles[i], UI_COLOR_BG, 0);
        lv_obj_set_style_bg_opa(s_tiles[i], LV_OPA_COVER, 0);
        lv_obj_set_style_pad_all(s_tiles[i], 0, 0);
        lv_obj_clear_flag(s_tiles[i], LV_OBJ_FLAG_SCROLLABLE);

        // 实时内容层（静止态可见；滑动期间隐藏并交由 PPA 硬件直出合成）
        lv_obj_t *content = lv_obj_create(s_tiles[i]);
        lv_obj_set_pos(content, 0, 0);
        lv_obj_set_size(content, UI_SCREEN_W, UI_CONTENT_H);
        lv_obj_set_style_bg_color(content, UI_COLOR_BG, 0);
        lv_obj_set_style_bg_opa(content, LV_OPA_COVER, 0);
        lv_obj_set_style_border_width(content, 0, 0);
        lv_obj_set_style_radius(content, 0, 0);
        lv_obj_set_style_pad_all(content, 0, 0);
        lv_obj_clear_flag(content, LV_OBJ_FLAG_SCROLLABLE);
        s_tile_content[i] = content;
    }

    // Tile 0: MON 模态，内嵌 4 套完整表盘容器（仅当前激活表盘可见，零重建瞬切）
    for (uint8_t i = 0; i < UI_WATCHFACE_COUNT; i++) {
        lv_obj_t *cont = lv_obj_create(s_tile_content[0]);
        lv_obj_set_pos(cont, 0, 0);
        lv_obj_set_size(cont, UI_SCREEN_W, UI_CONTENT_H);
        lv_obj_set_style_bg_color(cont, UI_COLOR_BG, 0);
        lv_obj_set_style_bg_opa(cont, LV_OPA_COVER, 0);
        lv_obj_set_style_border_width(cont, 0, 0);
        lv_obj_set_style_radius(cont, 0, 0);
        lv_obj_set_style_pad_all(cont, 0, 0);
        lv_obj_clear_flag(cont, LV_OBJ_FLAG_SCROLLABLE);
        s_mon_faces[i] = cont;
    }

    face_swiss_create(s_mon_faces[0]);
    face_braun_create(s_mon_faces[1]);
    face_matrix_create(s_mon_faces[2]);
    face_avionics_create(s_mon_faces[3]);
    apply_mon_face_visibility(s_active_face, false);

    // Tile 1: AUD 声学频谱仪 + Hi-Fi 媒体中控
    mode_audio_create(s_tile_content[1], on_audio_action_cb);

    // Tile 2: GAL 7MB 艺术画廊 + 瑞士机械翻页钟
    mode_gallery_create(s_tile_content[2]);

    // Tile 3: AI 极简状态灯塔（纯实时状态 + 双引擎心跳泳道 + 64s 并发脉冲心电图，零按钮）
    const mode_ai_beacon_callbacks_t ai_cbs = {
        .on_action = on_audio_action_cb,
    };
    mode_ai_beacon_create(s_tile_content[3], &ai_cbs);

    // Tile 4: TKN 剩余额度（Codex 5H/7D + Antigravity 4 窗）+ Token 统计 + 30D 曲线 + 98D 热力图
    mode_ai_stats_create(s_tile_content[4]);
}

static void apply_light_theme_in_lvgl(bool light, bool notify_host)
{
    if (light == ui_theme_is_light()) return;
    ui_theme_set_light(light);
    s_light_dirty = true;
    if (notify_host) {
        schedule_state_tx();
    }

    telemetry_snapshot_t snap = {0};
    telemetry_store_get_snapshot(&snap);
    audio_snapshot_t audio = {0};
    audio_store_get_snapshot(&audio);
    ai_snapshot_t ai = {0};
    ai_store_get_snapshot(&ai);
    s_accent_col = ui_accent_color(snap.accent_rgb);

    if (s_scr != NULL) {
        lv_obj_set_style_bg_color(s_scr, UI_COLOR_BG, 0);
    }
    if (s_tileview != NULL) {
        lv_obj_set_style_bg_color(s_tileview, UI_COLOR_BG, 0);
    }
    ui_dock_restyle(&s_dock);

    exit_scroll_snapshot_mode_ex(false);
    invalidate_tile_snapshot(-1, true);
    for (uint8_t i = 0; i < UI_MODE_COUNT; i++) {
        if (s_tiles[i] != NULL) {
            lv_obj_clean(s_tiles[i]);
        }
        s_tile_content[i] = NULL;
    }
    memset(s_mon_faces, 0, sizeof(s_mon_faces));
    populate_all_modes();
    update_nav_indicators(s_cur_mode, false);

    s_last_bg_sync_ver = UINT32_MAX;
    s_last_config_ver = UINT32_MAX;
    update_active_mon_face(&snap);
    mode_audio_update(&audio, &snap);
    mode_gallery_update(&snap, s_cur_mode == 2);
    mode_ai_beacon_update(&ai, &snap);
    mode_ai_stats_update(&ai, &snap);

    if (s_scr != NULL) {
        lv_obj_invalidate(s_scr);
    }
    ESP_LOGI(TAG, "已切换主题为 %s", light ? "白色 (Gallery White #FFFFFF)" : "纯黑 (#000000)");
}

static void create_ota_overlay(lv_obj_t *scr)
{
    s_ota_overlay = lv_obj_create(scr);
    lv_obj_set_size(s_ota_overlay, UI_SCREEN_W, UI_SCREEN_H);
    lv_obj_set_pos(s_ota_overlay, 0, 0);
    lv_obj_set_style_bg_color(s_ota_overlay, lv_color_hex(0x000000), 0);
    lv_obj_set_style_bg_opa(s_ota_overlay, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_ota_overlay, 0, 0);
    lv_obj_set_style_radius(s_ota_overlay, 0, 0);
    lv_obj_set_style_pad_all(s_ota_overlay, 0, 0);
    lv_obj_clear_flag(s_ota_overlay, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(s_ota_overlay, LV_OBJ_FLAG_HIDDEN);

    lv_obj_t *hdr = ui_create_label(s_ota_overlay, "MONOLITH // USB OTA", &font_monolith_16, lv_color_hex(0x78787C), 4);
    lv_obj_align(hdr, LV_ALIGN_CENTER, 0, -160);

    s_ota_pct_lbl = ui_create_label(s_ota_overlay, "0%", &font_monolith_144, lv_color_hex(0xF5F5F3), 0);
    lv_obj_set_style_text_letter_space(s_ota_pct_lbl, -4, 0);
    lv_obj_align(s_ota_pct_lbl, LV_ALIGN_CENTER, 0, -30);

    lv_obj_t *track = lv_obj_create(s_ota_overlay);
    lv_obj_set_size(track, 340, 8);
    lv_obj_align(track, LV_ALIGN_CENTER, 0, 96);
    lv_obj_set_style_bg_color(track, lv_color_hex(0x1C1C1E), 0);
    lv_obj_set_style_bg_opa(track, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(track, 0, 0);
    lv_obj_set_style_radius(track, 0, 0);
    lv_obj_set_style_pad_all(track, 0, 0);

    s_ota_bar_fill = lv_obj_create(track);
    lv_obj_set_size(s_ota_bar_fill, 0, 8);
    lv_obj_set_pos(s_ota_bar_fill, 0, 0);
    lv_obj_set_style_bg_color(s_ota_bar_fill, UI_COLOR_RED, 0);
    lv_obj_set_style_bg_opa(s_ota_bar_fill, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_ota_bar_fill, 0, 0);
    lv_obj_set_style_radius(s_ota_bar_fill, 0, 0);

    s_ota_status_lbl = ui_create_label(s_ota_overlay, "PREPARING...", &font_monolith_16, lv_color_hex(0xA0A09E), 2);
    lv_obj_align(s_ota_status_lbl, LV_ALIGN_CENTER, 0, 146);

    lv_obj_t *warn = ui_create_label(s_ota_overlay, "DO NOT UNPLUG USB CABLE", &font_monolith_14, lv_color_hex(0x525256), 3);
    lv_obj_align(warn, LV_ALIGN_CENTER, 0, 210);
}

static void sync_ota_overlay_if_dirty(void)
{
    bool dirty = false, active = false;
    uint8_t pct = 0;
    char text[64] = {0};

    portENTER_CRITICAL(&s_ota_ui_lock);
    if (s_ota_ui_dirty) {
        dirty = true;
        s_ota_ui_dirty = false;
        active = s_ota_ui_active;
        pct = s_ota_ui_pct;
        memcpy(text, s_ota_ui_text, sizeof(text));
    }
    portEXIT_CRITICAL(&s_ota_ui_lock);

    if (!dirty || s_ota_overlay == NULL) return;

    if (active) {
        exit_scroll_snapshot_mode();
        if (bsp_display_is_sleeping()) {
            apply_sleep_in_lvgl(false, false);
        }
        lv_obj_clear_flag(s_ota_overlay, LV_OBJ_FLAG_HIDDEN);
        lv_obj_move_foreground(s_ota_overlay);
        char pbuf[16];
        snprintf(pbuf, sizeof(pbuf), "%u%%", pct);
        ui_label_set_text_if_changed(s_ota_pct_lbl, pbuf);
        ui_label_set_text_if_changed(s_ota_status_lbl, text[0] ? text : "UPDATING...");
        ui_set_bar_if_changed(s_ota_bar_fill, (int32_t)((uint32_t)pct * 340U / 100U), s_accent_col);
    } else {
        lv_obj_add_flag(s_ota_overlay, LV_OBJ_FLAG_HIDDEN);
    }
}

static void update_active_mon_face(const telemetry_snapshot_t *snap)
{
    switch (s_active_face) {
        case 0: face_swiss_update(snap);    break;
        case 1: face_braun_update(snap);    break;
        case 2: face_matrix_update(snap);   break;
        default: face_avionics_update(snap); break;
    }
}

static atomic_bool s_tick_seen;
bool ui_manager_tick_seen(void) { return atomic_load(&s_tick_seen); }

// 降低静态页面的模型和格式化频率。LVGL 触控和滚动动画仍独立按事件调度。
#define UI_FRAME_MS 16U
#define UI_IDLE_MS 100U
#define UI_SLEEP_MS 1000U
static uint32_t s_ui_period = UI_FRAME_MS;

static void set_cadence(lv_timer_t *timer, uint32_t ms)
{
    if (s_ui_period != ms) {
        lv_timer_set_period(timer, ms);
        s_ui_period = ms;
    }
}

static uint32_t next_ui_period(const telemetry_snapshot_t *snap, bool alert)
{
    if (alert || s_scrolling || s_cur_mode == 1 || s_cur_mode == 3) return UI_FRAME_MS;
    if (s_cur_mode == 2) return mode_gallery_next_tick_ms(UI_IDLE_MS, s_last_tick_us);
    if (s_cur_mode == 4) return UI_IDLE_MS;
    // 遥测平滑收敛后，等待下一包 USB 主动唤醒。浮点误差最多延后降频。
    if (snap->mode == TELEMETRY_MODE_DEMO ||
        snap->smooth.valid != snap->raw.valid ||
        memcmp((const uint8_t *)&snap->smooth + offsetof(telemetry_metrics_t, cpu_usage),
               (const uint8_t *)&snap->raw + offsetof(telemetry_metrics_t, cpu_usage),
               sizeof(snap->raw) - offsetof(telemetry_metrics_t, cpu_usage)) != 0) return UI_FRAME_MS;
    return UI_IDLE_MS;
}

static void ui_tick_timer_cb(lv_timer_t *timer)
{
    if (!atomic_load(&s_tick_seen)) atomic_store(&s_tick_seen, true);
    const int64_t now = esp_timer_get_time();
    const bool was_paused = s_ui_period == UI_SLEEP_MS || bsp_display_is_sleeping();
    const float dt = (!was_paused && s_last_tick_us > 0) ? ((float)(now - s_last_tick_us) / 1000000.0f) : 0.0167f;
    s_last_tick_us = now;

    // 1. 优先消费 OTA 进度浮层
    sync_ota_overlay_if_dirty();
    if (s_ota_overlay != NULL && !lv_obj_has_flag(s_ota_overlay, LV_OBJ_FLAG_HIDDEN)) {
        set_cadence(timer, UI_SLEEP_MS);
        return;
    }

    // 2. 消费跨线程控制请求
    const int rsleep = atomic_exchange(&s_req_sleep, -1);
    static int64_t touch_until_us;
    if (rsleep == 2) touch_until_us = now + 30000000LL;
    if (rsleep >= 0 && rsleep <= 2) {
        apply_sleep_in_lvgl(rsleep == 1, false);
    } else if (atomic_exchange(&s_req_live_wake, false) && bsp_display_is_sleeping() && s_auto_slept) {
        apply_sleep_in_lvgl(false, false);
    }
    const int rrot = atomic_exchange(&s_req_rot180, -1);
    if (rrot == 0 || rrot == 1) {
        apply_rot180_in_lvgl(rrot == 1);
    }
    const int rlight = atomic_exchange(&s_req_light, -1);
    if (rlight >= 0 && rlight <= 3) {
        apply_light_theme_in_lvgl((rlight & 1) != 0, rlight >= 2);
    }
    const int rlock = atomic_exchange(&s_req_lock, -1);
    if (rlock == 0 || rlock == 1) {
        bsp_touch_set_locked(rlock == 1);
    }
    const int rface = atomic_exchange(&s_req_face, -1);
    if (rface >= 0 && rface < UI_WATCHFACE_COUNT) {
        apply_mon_face_visibility((uint8_t)rface, true);
        if (s_cur_mode != 0) {
            jump_to_mode(0, LV_ANIM_ON, true);
        }
    }
    const int rmode = atomic_exchange(&s_req_mode, -1);
    if (rmode >= 0 && rmode < UI_MODE_COUNT) {
        jump_to_mode((uint8_t)rmode, LV_ANIM_ON, true);
    }
    const int rgal = atomic_exchange(&s_req_gal_slot, -1);
    if ((rgal >= 0 && rgal < (int)GALLERY_MAX_SLOTS) || rgal == (int)GALLERY_CLIP_SLOT) {
        mode_gallery_show_slot((uint8_t)rgal);
        invalidate_tile_snapshot(2, false);
        jump_to_mode(2, LV_ANIM_ON, true);
        schedule_state_tx();
    }
    const int rb = atomic_exchange(&s_req_bl, -1);
    const int dim = atomic_exchange(&s_req_dim, -1);
    if (dim >= 0) s_host_dim = dim != 0;
    if (rb >= 0 && rb <= 100 && rb != brightness_ctrl_get()) {
        brightness_ctrl_set((uint8_t)rb);
    }
    if ((dim >= 0 || rb >= 0) && !s_offline_dimmed) apply_effective_brightness();
    if (atomic_exchange(&s_req_theme_save, false)) {
        s_theme_dirty = true;
        s_theme_dirty_us = now;
    }

    flush_state_tx_if_dirty(now);

    if (bsp_display_is_sleeping()) {
        set_cadence(timer, s_state_tx_dirty ? UI_IDLE_MS : UI_SLEEP_MS);
        if (now - s_last_nvs_flush_us >= 1000000LL) {
            s_last_nvs_flush_us = now;
            brightness_ctrl_flush_if_dirty();
            flush_face_and_mode_if_dirty(now);
            flush_rot_if_dirty();
            flush_light_if_dirty();
        }
        return;
    }

    // 3. 按实际经过时间推进监控与音频。
    telemetry_store_tick(dt);
    telemetry_snapshot_t snap = {0};
    telemetry_store_get_snapshot(&snap);

    // 不可见的频谱无需逐帧计算 32 段指数平滑。低频维护峰值和超时。
    static int64_t last_audio_us;
    const int64_t audio_elapsed = now - last_audio_us;
    if (s_cur_mode == 1 || audio_elapsed >= 100000 || was_paused) {
        audio_store_tick((float)audio_elapsed * 1e-6f, snap.mode == TELEMETRY_MODE_DEMO);
        last_audio_us = now;
    }

    // 滑动期冻结控件重绘；滚动结束事件丢失时，空闲 150ms 后恢复。
    if (s_scrolling) {
        if (s_tileview != NULL && !lv_obj_is_scrolling(s_tileview)) {
            if (s_scroll_idle_since_us == 0) {
                s_scroll_idle_since_us = now;
            } else if (now - s_scroll_idle_since_us >= 150000LL) {
                exit_scroll_snapshot_mode_ex(true);
            }
        } else {
            s_scroll_idle_since_us = 0;
        }
        if (s_scrolling) {
            set_cadence(timer, UI_FRAME_MS);
            return;
        }
    }

    ai_snapshot_t ai = {0};
    ai_store_expire(now);
    ai_store_get_snapshot(&ai);
    if (s_cur_mode == 3) {
        mode_ai_beacon_tick(dt, &ai);
    }

    // 两级 PC 离线守护：断连 30s 平滑降暗切夜间翻页钟（不写 NVS）；断连 180s 彻底息屏防烧屏；PC 回连秒醒
    if (snap.mode == TELEMETRY_MODE_LIVE && s_offline_dimmed) {
        restore_from_offline_dim();
    } else if (snap.mode == TELEMETRY_MODE_OFFLINE && !snap.demo_forced && now >= touch_until_us) {
        if (snap.age_ms >= OFFLINE_SLEEP_MS) {
            apply_sleep_in_lvgl(true, true);
            set_cadence(timer, UI_SLEEP_MS);
            return;
        } else if (snap.age_ms >= OFFLINE_DIM_MS && !s_offline_dimmed) {
            s_offline_dimmed = true;
            s_pre_dim_mode = s_cur_mode;
            (void)bsp_display_set_brightness(OFFLINE_DIM_BL_PCT);
            if (s_cur_mode != 2) {
                jump_to_mode(2, LV_ANIM_ON, false);
            }
        }
    }

    const bool cfg_changed = (snap.config_version != s_last_config_ver);
    if (cfg_changed) {
        s_last_config_ver = snap.config_version;
        s_accent_col = ui_accent_color(snap.accent_rgb);
        update_nav_indicators(s_cur_mode, false);
        invalidate_tile_snapshot(-1, false);
    }

    // 顶部 2px 状态光带：高温红警 60Hz 呼吸 > AI 完成/待确认绿橙脉冲 > LIVE 信号色 > 离线暗灰
    const bool thermal_alert = telemetry_hot(&snap);
    const bool ai_attn = !thermal_alert && ai_store_has_attention();
    const bool bar_pulse = thermal_alert || ai_attn;
    if (bar_pulse) {
        s_alert_pulse_phase += dt * (thermal_alert ? 5.0f : 3.6f);
        if (s_alert_pulse_phase > 6.2831853f) s_alert_pulse_phase -= 6.2831853f;
        const lv_opa_t opa = (lv_opa_t)(90.0f + 165.0f * (0.5f + 0.5f * sinf(s_alert_pulse_phase)));
        const lv_color_t bar_col = thermal_alert ? UI_COLOR_RED :
                                   (ai.beacon_state == AI_STATE_READY ? lv_color_hex(0x22C55E) : lv_color_hex(0xF59E0B));
        ui_set_bg_color_if_changed(s_top_accent_bar, bar_col);
        lv_obj_set_style_bg_opa(s_top_accent_bar, opa, 0);
    } else {
        s_alert_pulse_phase = 0.0f;
        if (lv_obj_get_style_bg_opa(s_top_accent_bar, 0) != LV_OPA_COVER) {
            lv_obj_set_style_bg_opa(s_top_accent_bar, LV_OPA_COVER, 0);
        }
        ui_set_bg_color_if_changed(s_top_accent_bar,
                                   (snap.mode == TELEMETRY_MODE_LIVE) ? s_accent_col : UI_COLOR_RULE);
    }

    // The active page always consumes the model. Cached neighbors catch up
    // on landing, without advancing their label/geometry caches offscreen.
    const bool sync_bg = cfg_changed || snap.hist_version != s_last_bg_sync_ver;
    if (sync_bg) s_last_bg_sync_ver = snap.hist_version;
    if (s_cur_mode == 0 || (sync_bg && !page_frozen(0))) update_active_mon_face(&snap);
    if (s_cur_mode == 1 || (sync_bg && !page_frozen(1))) {
        audio_snapshot_t audio;
        audio_store_get_snapshot(&audio);
        mode_audio_update(&audio, &snap);
    }
    if (s_cur_mode == 2 || (sync_bg && !page_frozen(2))) mode_gallery_update(&snap, s_cur_mode == 2);
    if (s_cur_mode == 3 || (sync_bg && !page_frozen(3))) mode_ai_beacon_update(&ai, &snap);
    if (s_cur_mode == 4 || (sync_bg && !page_frozen(4))) mode_ai_stats_update(&ai, &snap);

    set_cadence(timer, next_ui_period(&snap, bar_pulse));

    // 空闲时分段预热，触摸优先。
    prewarm_adjacent_snapshots(now);

    // 5. 每 10 分钟执行 ±1px 无感防液晶残影微移
    if (now - s_last_shift_us >= PIXEL_SHIFT_PERIOD) {
        s_last_shift_us = now;
        s_shift_step = (uint8_t)((s_shift_step + 1U) & 7U);
        lv_obj_set_pos(s_tileview, dx_tbl[s_shift_step], UI_HEADER_H + dy_tbl[s_shift_step]);
        invalidate_tile_snapshot((int)s_cur_mode, false);
    }

    // 6. 每秒检查 NVS 防抖落盘
    if (now - s_last_nvs_flush_us >= 1000000LL) {
        s_last_nvs_flush_us = now;
        brightness_ctrl_flush_if_dirty();
        flush_face_and_mode_if_dirty(now);
        flush_theme_if_dirty(now, &snap);
        flush_rot_if_dirty();
        flush_light_if_dirty();
    }
}

esp_err_t ui_manager_init(lv_display_t *disp)
{
    ESP_RETURN_ON_FALSE(disp != NULL, ESP_ERR_INVALID_ARG, TAG, "disp 为空");
    ESP_RETURN_ON_FALSE(bsp_lvgl_lock(0), ESP_FAIL, TAG, "获取 LVGL 锁失败");

    const uint8_t init_face = load_saved_u8(NVS_KEY_FACE, UI_WATCHFACE_COUNT);
    const uint8_t init_mode = load_saved_u8(NVS_KEY_MODE, UI_MODE_COUNT);
    load_saved_light_theme();
    load_saved_theme();
    s_active_face = init_face;
    s_cur_mode = init_mode;

    s_disp = disp;
    s_scr = lv_display_get_screen_active(disp);
    lv_obj_set_style_bg_color(s_scr, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(s_scr, LV_OPA_COVER, 0);
    lv_obj_clear_flag(s_scr, LV_OBJ_FLAG_SCROLLABLE);

    // 1. 全屏无顶栏 5 模态横向滑动容器（440x1844 + 滑动快照加速）
    init_scroll_snapshots();
    s_tileview = lv_tileview_create(s_scr);
    lv_obj_set_size(s_tileview, UI_SCREEN_W, UI_CONTENT_H);
    lv_obj_set_pos(s_tileview, 0, UI_HEADER_H);
    lv_obj_set_style_bg_color(s_tileview, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(s_tileview, LV_OPA_COVER, 0);
    lv_obj_set_scrollbar_mode(s_tileview, LV_SCROLLBAR_MODE_OFF);
    // 关闭边界弹性减速：既消除 01 MON / 05 TKN 起滑首帧被 LVGL 除以 4 的阻滞，又防止越界负滚动
    lv_obj_clear_flag(s_tileview, LV_OBJ_FLAG_SCROLL_ELASTIC);
    lv_obj_add_event_cb(s_tileview, on_tile_changed, LV_EVENT_VALUE_CHANGED, NULL);
    lv_obj_add_event_cb(s_tileview, on_tileview_scroll_begin, LV_EVENT_SCROLL_BEGIN, NULL);
    lv_obj_add_event_cb(s_tileview, on_tileview_scroll, LV_EVENT_SCROLL, NULL);
    lv_obj_add_event_cb(s_tileview, on_tileview_scroll_end, LV_EVENT_SCROLL_END, NULL);

    // 全部 5 页均开放双向水平滚动，避免 01 MON / 05 TKN 滑到一半想往回拖时被单向 dir 锁死
    for (uint8_t i = 0; i < UI_MODE_COUNT; i++) {
        s_tiles[i] = lv_tileview_add_tile(s_tileview, i, 0, LV_DIR_HOR);
    }

    populate_all_modes();

    // 2. 顶部 2px 极简状态光带
    s_top_accent_bar = lv_obj_create(s_scr);
    lv_obj_set_size(s_top_accent_bar, UI_SCREEN_W, UI_ACCENT_H);
    lv_obj_set_pos(s_top_accent_bar, 0, 0);
    lv_obj_set_style_bg_color(s_top_accent_bar, s_accent_col, 0);
    lv_obj_set_style_bg_opa(s_top_accent_bar, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_top_accent_bar, 0, 0);
    lv_obj_set_style_radius(s_top_accent_bar, 0, 0);
    lv_obj_clear_flag(s_top_accent_bar, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);

    // 3. 底部 5-Mode Dock（MON / AUD / GAL / PAD / LIF）
    ui_dock_create(&s_dock, s_scr, s_mode_labels, on_nav_btn_clicked);

    // 4. 全屏 USB OTA 升级进度浮层
    create_ota_overlay(s_scr);

    telemetry_snapshot_t init_snap = {0};
    telemetry_store_get_snapshot(&init_snap);
    audio_snapshot_t init_audio = {0};
    audio_store_get_snapshot(&init_audio);
    ai_snapshot_t init_ai = {0};
    ai_store_get_snapshot(&init_ai);
    update_active_mon_face(&init_snap);
    mode_audio_update(&init_audio, &init_snap);
    mode_gallery_update(&init_snap, s_cur_mode == 2);
    mode_ai_beacon_update(&init_ai, &init_snap);
    mode_ai_stats_update(&init_ai, &init_snap);
    s_last_bg_sync_ver = init_snap.hist_version;
    s_last_config_ver = init_snap.config_version;

    jump_to_mode(init_mode, LV_ANIM_OFF, false);

    s_last_tick_us = esp_timer_get_time();
    s_last_shift_us = s_last_tick_us;
    lv_timer_t *ui_timer = lv_timer_create(ui_tick_timer_cb, UI_FRAME_MS, NULL);
    if (ui_timer == NULL) {
        bsp_lvgl_unlock();
        return ESP_ERR_NO_MEM;
    }

    s_warm_timer = lv_timer_create(prewarm_band, UI_FRAME_MS, NULL);
    if (s_warm_timer) lv_timer_pause(s_warm_timer);
    bsp_lvgl_bind_ui_timer(ui_timer);
    bsp_lvgl_unlock();
    return ESP_OK;
}

void ui_manager_request_face(uint8_t face_idx)
{
    if (face_idx < UI_WATCHFACE_COUNT) {
        atomic_store(&s_req_face, (int)face_idx);
        bsp_lvgl_wake(BSP_LVGL_EVT_USER);
    }
}

void ui_manager_request_mode(uint8_t mode_idx)
{
    if (mode_idx < UI_MODE_COUNT) {
        atomic_store(&s_req_mode, (int)mode_idx);
        bsp_lvgl_wake(BSP_LVGL_EVT_USER);
    }
}

void ui_manager_request_brightness(uint8_t percent)
{
    if (percent <= 100) {
        atomic_store(&s_req_bl, (int)percent);
        bsp_lvgl_wake(BSP_LVGL_EVT_USER);
    }
}

void ui_manager_notify_theme_changed(void)
{
    atomic_store(&s_req_theme_save, true);
    bsp_lvgl_wake(BSP_LVGL_EVT_USER);
}

void ui_manager_request_sleep(bool sleep)
{
    atomic_store(&s_req_sleep, sleep ? 1 : 0);
    bsp_lvgl_wake(BSP_LVGL_EVT_USER);
}

void ui_manager_request_rot180(bool rot180)
{
    atomic_store(&s_req_rot180, rot180 ? 1 : 0);
    bsp_lvgl_wake(BSP_LVGL_EVT_USER);
}

void ui_manager_request_light_theme(bool light)
{
    atomic_store(&s_req_light, light ? 1 : 0);
    bsp_lvgl_wake(BSP_LVGL_EVT_USER);
}

void ui_manager_request_touch_lock(bool locked)
{
    atomic_store(&s_req_lock, locked ? 1 : 0);
    bsp_lvgl_wake(BSP_LVGL_EVT_USER);
}

void ui_manager_set_ota_progress(bool active, uint8_t pct, const char *status_text)
{
    portENTER_CRITICAL(&s_ota_ui_lock);
    const bool notify = !s_ota_ui_dirty;
    s_ota_ui_active = active;
    s_ota_ui_pct = pct > 100 ? 100 : pct;
    if (status_text != NULL) {
        strncpy(s_ota_ui_text, status_text, sizeof(s_ota_ui_text) - 1);
        s_ota_ui_text[sizeof(s_ota_ui_text) - 1] = '\0';
    } else {
        s_ota_ui_text[0] = '\0';
    }
    s_ota_ui_dirty = true;
    portEXIT_CRITICAL(&s_ota_ui_lock);
    if (notify) bsp_lvgl_wake(BSP_LVGL_EVT_USER);
}

void ui_manager_notify_poster_uploaded(uint8_t slot)
{
    if (slot < GALLERY_MAX_SLOTS || slot == GALLERY_CLIP_SLOT) {
        atomic_store(&s_req_gal_slot, (int)slot);
        bsp_lvgl_wake(BSP_LVGL_EVT_USER);
    }
}

void ui_manager_notify_live_rx(void)
{
    atomic_store(&s_req_live_wake, true);
    bsp_lvgl_wake(BSP_LVGL_EVT_USER);
}

void ui_manager_get_perf(ui_manager_perf_t *out)
{
    if (out == NULL) return;
    uint8_t ready = 0;
    for (int k = 0; k < SNAP_SLOTS; k++) {
        if (s_snap_owner[k] >= 0 && !s_snap_stale[k]) {
            ready++;
        }
    }
    portENTER_CRITICAL(&s_perf_lock);
    out->last_enter_us = s_perf_last_enter_us;
    out->last_snap_us = s_perf_last_snap_us;
    out->last_land_us = s_perf_last_land_us;
    out->prewarm_hits = s_perf_prewarm_hits;
    out->sync_misses = s_perf_sync_misses;
    out->shift_step = s_shift_step;
    out->slots_ready = ready;
    portEXIT_CRITICAL(&s_perf_lock);
}
