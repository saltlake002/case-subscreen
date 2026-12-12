// -*- coding: utf-8 -*-
// Monolith v3.0 无顶栏 60Hz 仪表套件主管理器
// 0=SWISS, 1=BRAUN, 2=MATRIX, 3=AVIONICS, 4=CONTROL
// 支持：NVS 全量记忆 · 60Hz VSync 锁相 · 硬件 180° 翻转 · 零漏光睡眠/轻触唤醒 · 防误触锁 · 像素微移 · USB OTA 进度浮层

#include "ui_manager.h"
#include "bsp_display.h"
#include "bsp_touch.h"
#include "comm/usb_link.h"
#include "core/brightness_ctrl.h"
#include "core/telemetry_store.h"
#include "face_avionics.h"
#include "face_braun.h"
#include "face_matrix.h"
#include "face_swiss.h"
#include "page_control.h"
#include "ui_theme.h"

#include <math.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>

#include "esp_check.h"
#include "esp_log.h"
#include "esp_lvgl_port.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/portmacro.h"
#include "nvs.h"

#define UI_PAGE_COUNT        5
#define UI_WATCHFACE_COUNT   4
#define NVS_NAMESPACE        "subscreen"
#define NVS_KEY_FACE         "face_idx"
#define NVS_KEY_ACCENT       "accent"
#define NVS_KEY_CPU_ALERT    "cpu_alrt"
#define NVS_KEY_GPU_ALERT    "gpu_alrt"
#define NVS_KEY_ROT180       "rot180"
#define NVS_KEY_LIGHT        "light_th"
#define FACE_SAVE_DEBOUNCE   1500000LL
#define STATE_TX_DEBOUNCE_US 250000LL
#define OFFLINE_SLEEP_MS     45000U   // PC 关机/断流超过 45 秒自动零漏光息屏
#define PIXEL_SHIFT_PERIOD   (10LL * 60LL * 1000000LL) // 每 10 分钟 ±1px 无感防残影

static const ui_palette_t s_pal_dark = {
    .bg       = 0x000000U,
    .rule     = 0x262626U,
    .rule_dim = 0x161618U,
    .track    = 0x18181AU,
    .dot_off  = 0x0E0E0EU,
    .ink      = 0xF5F5F3U,
    .silver   = 0xA0A09EU,
    .muted    = 0x666666U,
    .dim      = 0x444444U,
};

static const ui_palette_t s_pal_light = {
    .bg       = 0xFFFFFFU,
    .rule     = 0xD6D6DAU,
    .rule_dim = 0xE8E8ECU,
    .track    = 0xE4E4E8U,
    .dot_off  = 0xE6E6EAU,
    .ink      = 0x111111U,
    .silver   = 0x4A4A4DU,
    .muted    = 0x727276U,
    .dim      = 0x9A9A9FU,
};

static bool s_light_theme = false;

void ui_theme_set_light(bool light)
{
    s_light_theme = light;
}

bool ui_theme_is_light(void)
{
    return s_light_theme;
}

const ui_palette_t *ui_theme_palette(void)
{
    return s_light_theme ? &s_pal_light : &s_pal_dark;
}

static const char *TAG = "ui_manager";
static const char *s_page_titles[UI_PAGE_COUNT] = {
    "01 / SWISS",
    "02 / BRAUN",
    "03 / MATRIX",
    "04 / HUD",
    "05 / CONTROL",
};
static const char *s_tab_labels[UI_PAGE_COUNT] = { "01", "02", "03", "04", "CTL" };

static lv_obj_t *s_scr = NULL;
static lv_obj_t *s_top_accent_bar = NULL;
static lv_obj_t *s_tileview = NULL;
static lv_obj_t *s_footer = NULL;
static lv_obj_t *s_tiles[UI_PAGE_COUNT] = {0};
static lv_obj_t *s_tab_lbls[UI_PAGE_COUNT] = {0};
static lv_obj_t *s_tab_bars[UI_PAGE_COUNT] = {0};

// USB OTA 全屏浮层对象
static lv_obj_t *s_ota_overlay = NULL;
static lv_obj_t *s_ota_pct_lbl = NULL;
static lv_obj_t *s_ota_status_lbl = NULL;
static lv_obj_t *s_ota_bar_fill = NULL;

static uint8_t s_cur_page = 0;
static uint8_t s_active_face = 0;
static bool s_face_dirty = false;
static int64_t s_face_dirty_us = 0;
static bool s_theme_dirty = false;
static int64_t s_theme_dirty_us = 0;
static bool s_rot_dirty = false;
static bool s_rot180 = false;
static bool s_light_dirty = false;
static bool s_auto_slept = false;
static bool s_state_tx_dirty = false;
static int64_t s_state_tx_since_us = 0;
static float s_alert_pulse_phase = 0.0f;
static lv_color_t s_accent_col = {0};

// 跨线程原子请求（通信/触摸/OTA 线程写入，LVGL 60Hz 定时器消费，彻底消除竞态）
static atomic_int s_req_page = -1;
static atomic_int s_req_bl = -1;
static atomic_int s_req_sleep = -1;   // -1=none, 0=wake, 1=sleep
static atomic_int s_req_rot180 = -1;  // -1=none, 0=0deg, 1=180deg
static atomic_int s_req_light = -1;   // -1=none, 0=black, 1=white
static atomic_bool s_req_theme_save = false;
static atomic_bool s_req_touch_unlocked = false;
static atomic_bool s_req_live_wake = false;

static portMUX_TYPE s_ota_ui_lock = portMUX_INITIALIZER_UNLOCKED;
static bool s_ota_ui_dirty = false;
static bool s_ota_ui_active = false;
static uint8_t s_ota_ui_pct = 0;
static char s_ota_ui_text[64] = {0};

static int64_t s_last_tick_us = 0;
static int64_t s_last_nvs_flush_us = 0;
static int64_t s_last_shift_us = 0;
static uint8_t s_shift_step = 0;
static uint32_t s_last_bg_sync_ver = UINT32_MAX;
static uint32_t s_last_config_ver = UINT32_MAX;

static void on_touch_wake_cb(void)
{
    atomic_store(&s_req_sleep, 0);
}

static void on_touch_unlocked_cb(void)
{
    atomic_store(&s_req_touch_unlocked, true);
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
    if (!s_rot_dirty) {
        return;
    }
    s_rot_dirty = false;
    nvs_handle_t h = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_u8(h, NVS_KEY_ROT180, s_rot180 ? 1U : 0U);
        nvs_commit(h);
        nvs_close(h);
        ESP_LOGI(TAG, "屏幕方向 %s 已保存到 NVS", s_rot180 ? "180°" : "0°");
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
    if (!s_light_dirty) {
        return;
    }
    s_light_dirty = false;
    nvs_handle_t h = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_u8(h, NVS_KEY_LIGHT, ui_theme_is_light() ? 1U : 0U);
        nvs_commit(h);
        nvs_close(h);
        ESP_LOGI(TAG, "底色主题已保存到 NVS: %s", ui_theme_is_light() ? "白色 (Gallery White)" : "纯黑 (#000000)");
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
    if (!s_theme_dirty || (now_us - s_theme_dirty_us < FACE_SAVE_DEBOUNCE)) {
        return;
    }
    s_theme_dirty = false;
    nvs_handle_t h = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_u32(h, NVS_KEY_ACCENT, snap->accent_rgb & 0x00FFFFFFU);
        nvs_set_u8(h, NVS_KEY_CPU_ALERT, snap->cpu_alert_c);
        nvs_set_u8(h, NVS_KEY_GPU_ALERT, snap->gpu_alert_c);
        nvs_commit(h);
        nvs_close(h);
        ESP_LOGI(TAG, "主题色 #%06lX 与温控阈值(%u/%u°C)已保存到 NVS",
                 (unsigned long)(snap->accent_rgb & 0x00FFFFFFU),
                 snap->cpu_alert_c, snap->gpu_alert_c);
    }
}

static uint8_t load_saved_face_idx(void)
{
    nvs_handle_t h = 0;
    uint8_t val = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READONLY, &h) == ESP_OK) {
        if (nvs_get_u8(h, NVS_KEY_FACE, &val) != ESP_OK || val >= UI_WATCHFACE_COUNT) {
            val = 0;
        }
        nvs_close(h);
    }
    return val;
}

static void flush_face_if_dirty(int64_t now_us)
{
    if (!s_face_dirty || (now_us - s_face_dirty_us < FACE_SAVE_DEBOUNCE)) {
        return;
    }
    s_face_dirty = false;
    nvs_handle_t h = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_u8(h, NVS_KEY_FACE, s_active_face);
        nvs_commit(h);
        nvs_close(h);
        ESP_LOGI(TAG, "当前表盘 %s 已保存到 NVS", s_page_titles[s_active_face]);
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
    char body[48];
    const int n = snprintf(body, sizeof(body), "STATE,%u,%u,%u,%u",
                           (unsigned)s_active_face,
                           (unsigned)brightness_ctrl_get(),
                           ui_theme_is_light() ? 1U : 0U,
                           s_rot180 ? 1U : 0U);
    if (n <= 0 || n >= (int)sizeof(body)) {
        return;
    }
    uint8_t x = 0;
    for (int i = 0; i < n; i++) {
        x ^= (uint8_t)body[i];
    }
    char frame[64];
    const int fn = snprintf(frame, sizeof(frame), "$%s*%02X\n", body, (unsigned)x);
    if (fn > 0) {
        usb_link_send(frame, (size_t)fn);
    }
}

static void apply_rot180_in_lvgl(bool rot180, bool notify_host)
{
    if (rot180 == s_rot180) {
        return;
    }
    s_rot180 = rot180;
    s_rot_dirty = true;
    bsp_display_set_rotation_180(rot180);
    bsp_touch_set_rotation_180(rot180);
    page_control_sync_rot180(rot180);
    if (s_scr != NULL) {
        lv_obj_invalidate(s_scr);
    }
    if (notify_host) {
        schedule_state_tx();
    }
}

static void apply_sleep_in_lvgl(bool sleep, bool is_auto)
{
    if (sleep) {
        s_auto_slept = is_auto;
        bsp_touch_set_sleep_intercept(true, on_touch_wake_cb);
        (void)bsp_display_set_sleep(true);
    } else {
        s_auto_slept = false;
        bsp_touch_set_sleep_intercept(false, NULL);
        (void)bsp_display_set_sleep(false);
        if (s_scr != NULL) {
            lv_obj_invalidate(s_scr);
        }
    }
}

static void update_nav_indicators(uint8_t idx, bool mark_dirty)
{
    s_cur_page = idx;
    for (uint8_t i = 0; i < UI_PAGE_COUNT; i++) {
        const bool active = (i == idx);
        lv_obj_set_style_text_color(s_tab_lbls[i], active ? UI_COLOR_WHITE : UI_COLOR_MUTED, 0);
        lv_obj_set_style_bg_color(s_tab_bars[i], active ? s_accent_col : UI_COLOR_BG, 0);
    }

    if (idx < UI_WATCHFACE_COUNT) {
        if (mark_dirty && idx != s_active_face) {
            s_face_dirty = true;
            s_face_dirty_us = esp_timer_get_time();
        }
        s_active_face = idx;
        page_control_sync_active_face(s_active_face);
    }
}

static void jump_to_page(uint8_t idx, lv_anim_enable_t anim, bool mark_dirty)
{
    if (idx >= UI_PAGE_COUNT) {
        return;
    }
    lv_tileview_set_tile_by_index(s_tileview, idx, 0, anim);
    update_nav_indicators(idx, mark_dirty);
}

static void on_tile_changed(lv_event_t *e)
{
    (void)e;
    lv_obj_t *active = lv_tileview_get_tile_active(s_tileview);
    for (uint8_t i = 0; i < UI_PAGE_COUNT; i++) {
        if (s_tiles[i] == active) {
            const uint8_t prev = s_cur_page;
            update_nav_indicators(i, true);
            if (i < UI_WATCHFACE_COUNT && i != prev) {
                schedule_state_tx();
            }
            break;
        }
    }
}

static void on_nav_btn_clicked(lv_event_t *e)
{
    const uint8_t idx = (uint8_t)(uintptr_t)lv_event_get_user_data(e);
    jump_to_page(idx, LV_ANIM_ON, true);
    if (idx < UI_WATCHFACE_COUNT) {
        schedule_state_tx();
    }
}

static void on_control_select_face(uint8_t face_idx)
{
    if (face_idx < UI_WATCHFACE_COUNT) {
        jump_to_page(face_idx, LV_ANIM_ON, true);
        schedule_state_tx();
    }
}

static void on_control_brightness_local(uint8_t pct)
{
    (void)pct;
    schedule_state_tx();
}

static void on_control_toggle_rot180(bool enabled)
{
    apply_rot180_in_lvgl(enabled, true);
}

static void on_control_toggle_light_theme(bool enabled)
{
    // 推迟到下一帧 60Hz 定时器安全重建界面，避免在开关自身回调栈内销毁控件；2/3 表示本地触控触发需同步主机
    atomic_store(&s_req_light, enabled ? 3 : 2);
}

static void on_control_toggle_touch_lock(bool locked)
{
    bsp_touch_set_locked(locked);
    page_control_sync_touch_lock(locked);
}

static void on_control_sleep_now(void)
{
    apply_sleep_in_lvgl(true, false);
}

static void populate_all_pages(void)
{
    const page_control_callbacks_t ctl_cbs = {
        .on_select_face = on_control_select_face,
        .on_brightness_local = on_control_brightness_local,
        .on_toggle_rot180 = on_control_toggle_rot180,
        .on_toggle_light_theme = on_control_toggle_light_theme,
        .on_toggle_touch_lock = on_control_toggle_touch_lock,
        .on_sleep_now = on_control_sleep_now,
    };
    face_swiss_create(s_tiles[0]);
    face_braun_create(s_tiles[1]);
    lv_obj_set_style_pad_top(s_tiles[0], 36, 0);
    lv_obj_set_style_pad_top(s_tiles[1], 36, 0);
    face_matrix_create(s_tiles[2]);
    face_avionics_create(s_tiles[3]);
    page_control_create(s_tiles[4], &ctl_cbs);
}

static void apply_light_theme_in_lvgl(bool light, bool notify_host)
{
    if (light == ui_theme_is_light()) {
        return;
    }
    ui_theme_set_light(light);
    s_light_dirty = true;
    if (notify_host) {
        schedule_state_tx();
    }

    telemetry_snapshot_t snap = {0};
    telemetry_store_get_snapshot(&snap);
    s_accent_col = ui_accent_color(snap.accent_rgb);

    if (s_scr != NULL) {
        lv_obj_set_style_bg_color(s_scr, UI_COLOR_BG, 0);
    }
    if (s_tileview != NULL) {
        lv_obj_set_style_bg_color(s_tileview, UI_COLOR_BG, 0);
    }
    if (s_footer != NULL) {
        lv_obj_set_style_bg_color(s_footer, UI_COLOR_BG, 0);
        lv_obj_set_style_border_color(s_footer, UI_COLOR_RULE, 0);
    }

    for (uint8_t i = 0; i < UI_PAGE_COUNT; i++) {
        if (s_tiles[i] != NULL) {
            lv_obj_clean(s_tiles[i]);
        }
    }
    populate_all_pages();

    page_control_sync_theme(snap.accent_rgb);
    page_control_sync_rot180(s_rot180);
    page_control_sync_light_theme(light);
    page_control_sync_touch_lock(bsp_touch_is_locked());
    page_control_sync_active_face(s_active_face);
    update_nav_indicators(s_cur_page, false);

    s_last_bg_sync_ver = UINT32_MAX;
    s_last_config_ver = UINT32_MAX;
    face_swiss_update(&snap);
    face_braun_update(&snap);
    face_matrix_update(&snap);
    face_avionics_update(&snap);
    page_control_update(&snap);

    if (s_scr != NULL) {
        lv_obj_invalidate(s_scr);
    }
    ESP_LOGI(TAG, "已切换主题为 %s", light ? "白色 (Gallery White #FFFFFF)" : "纯黑 (#000000)");
}

static void create_ota_overlay(lv_obj_t *scr)
{
    // OTA 浮层固定采用纯黑高对比诊断配色（不受白色主题影响）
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

    lv_obj_t *hdr = ui_create_label(s_ota_overlay, "MONOLITH // USB OTA", &lv_font_montserrat_16, lv_color_hex(0x78787C), 4);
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

    s_ota_status_lbl = ui_create_label(s_ota_overlay, "PREPARING...", &lv_font_montserrat_16, lv_color_hex(0xA0A09E), 2);
    lv_obj_align(s_ota_status_lbl, LV_ALIGN_CENTER, 0, 146);

    lv_obj_t *warn = ui_create_label(s_ota_overlay, "DO NOT UNPLUG USB CABLE", &lv_font_montserrat_14, lv_color_hex(0x525256), 3);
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

    if (!dirty || s_ota_overlay == NULL) {
        return;
    }

    if (active) {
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

static void ui_tick_timer_cb(lv_timer_t *timer)
{
    (void)timer;
    const int64_t now = esp_timer_get_time();
    const float dt = (s_last_tick_us > 0) ? ((float)(now - s_last_tick_us) / 1000000.0f) : 0.0167f;
    s_last_tick_us = now;

    // 1. 优先消费 OTA 进度浮层
    sync_ota_overlay_if_dirty();
    if (s_ota_overlay != NULL && !lv_obj_has_flag(s_ota_overlay, LV_OBJ_FLAG_HIDDEN)) {
        return;
    }

    // 2. 消费跨线程控制请求（睡眠/唤醒、方向翻转、明暗主题、切页、亮度、触控解锁、主题）
    const int rsleep = atomic_exchange(&s_req_sleep, -1);
    if (rsleep == 0 || rsleep == 1) {
        apply_sleep_in_lvgl(rsleep == 1, false);
    } else if (atomic_exchange(&s_req_live_wake, false) && bsp_display_is_sleeping() && s_auto_slept) {
        apply_sleep_in_lvgl(false, false);
    }
    const int rrot = atomic_exchange(&s_req_rot180, -1);
    if (rrot == 0 || rrot == 1) {
        apply_rot180_in_lvgl(rrot == 1, false);
    }
    const int rlight = atomic_exchange(&s_req_light, -1);
    if (rlight >= 0 && rlight <= 3) {
        apply_light_theme_in_lvgl((rlight & 1) != 0, rlight >= 2);
    }
    const int rp = atomic_exchange(&s_req_page, -1);
    if (rp >= 0 && rp < UI_PAGE_COUNT) {
        jump_to_page((uint8_t)rp, LV_ANIM_ON, true);
    }
    const int rb = atomic_exchange(&s_req_bl, -1);
    if (rb >= 0 && rb <= 100) {
        brightness_ctrl_set((uint8_t)rb);
        page_control_sync_brightness((uint8_t)rb);
    }
    if (atomic_exchange(&s_req_theme_save, false)) {
        s_theme_dirty = true;
        s_theme_dirty_us = now;
    }
    if (atomic_exchange(&s_req_touch_unlocked, false)) {
        page_control_sync_touch_lock(false);
    }

    flush_state_tx_if_dirty(now);

    // 睡眠时不驱动 LVGL 重绘（零 CPU / 零 PSRAM 带宽消耗，仅维持 1Hz NVS 检查）
    if (bsp_display_is_sleeping()) {
        if (now - s_last_nvs_flush_us >= 1000000LL) {
            s_last_nvs_flush_us = now;
            brightness_ctrl_flush_if_dirty();
            flush_face_if_dirty(now);
            flush_rot_if_dirty();
            flush_light_if_dirty();
        }
        return;
    }

    // 3. 推进本地平滑插值（60Hz VSync 锁相）
    telemetry_store_tick(dt);
    telemetry_snapshot_t snap = {0};
    telemetry_store_get_snapshot(&snap);

    // PC 关机/断流超过 45 秒自动零漏光息屏（避免主板 USB 待机供电整晚发白光）
    if (snap.mode == TELEMETRY_MODE_OFFLINE && !snap.demo_forced && snap.age_ms >= OFFLINE_SLEEP_MS) {
        apply_sleep_in_lvgl(true, true);
        return;
    }

    const bool cfg_changed = (snap.config_version != s_last_config_ver);
    if (cfg_changed) {
        s_last_config_ver = snap.config_version;
        s_accent_col = ui_accent_color(snap.accent_rgb);
        for (uint8_t i = 0; i < UI_PAGE_COUNT; i++) {
            ui_set_bg_color_if_changed(s_tab_bars[i], (i == s_cur_page) ? s_accent_col : UI_COLOR_BG);
        }
        page_control_sync_theme(snap.accent_rgb);
    }

    // 顶部 2px 极简状态光带：红警 60Hz 平滑呼吸警示 > LIVE 信号色微光 > DEMO 暗灰
    const bool thermal_alert = (snap.smooth.cpu_temp >= (float)snap.cpu_alert_c) ||
                               (snap.smooth.gpu_temp >= (float)snap.gpu_alert_c);
    if (thermal_alert) {
        s_alert_pulse_phase += dt * 5.0f;
        if (s_alert_pulse_phase > 6.2831853f) s_alert_pulse_phase -= 6.2831853f;
        const lv_opa_t opa = (lv_opa_t)(90.0f + 165.0f * (0.5f + 0.5f * sinf(s_alert_pulse_phase)));
        ui_set_bg_color_if_changed(s_top_accent_bar, UI_COLOR_RED);
        lv_obj_set_style_bg_opa(s_top_accent_bar, opa, 0);
    } else {
        s_alert_pulse_phase = 0.0f;
        if (lv_obj_get_style_bg_opa(s_top_accent_bar, 0) != LV_OPA_COVER) {
            lv_obj_set_style_bg_opa(s_top_accent_bar, LV_OPA_COVER, 0);
        }
        if (snap.mode == TELEMETRY_MODE_LIVE) {
            ui_set_bg_color_if_changed(s_top_accent_bar, s_accent_col);
        } else {
            ui_set_bg_color_if_changed(s_top_accent_bar, UI_COLOR_RULE);
        }
    }

    // 4. 当前可见页 60Hz 丝滑刷新；离屏页随 1Hz 历史步进同步
    const bool sync_bg = cfg_changed || (snap.hist_version != s_last_bg_sync_ver);
    if (sync_bg) {
        s_last_bg_sync_ver = snap.hist_version;
        face_swiss_update(&snap);
        face_braun_update(&snap);
        face_matrix_update(&snap);
        face_avionics_update(&snap);
        if (s_cur_page == 4 || cfg_changed) {
            page_control_update(&snap);
        }
    } else {
        switch (s_cur_page) {
            case 0: face_swiss_update(&snap);    break;
            case 1: face_braun_update(&snap);    break;
            case 2: face_matrix_update(&snap);   break;
            case 3: face_avionics_update(&snap); break;
            default: page_control_update(&snap); break;
        }
    }

    // 5. 每 10 分钟执行 ±1px 无感防液晶残影微移
    if (now - s_last_shift_us >= PIXEL_SHIFT_PERIOD) {
        s_last_shift_us = now;
        static const int8_t dx_tbl[8] = { 0, 1, 1, 0, -1, -1, -1, 0 };
        static const int8_t dy_tbl[8] = { 0, 0, 1, 1, 1, 0, -1, -1 };
        s_shift_step = (uint8_t)((s_shift_step + 1U) & 7U);
        lv_obj_set_pos(s_tileview, dx_tbl[s_shift_step], UI_HEADER_H + dy_tbl[s_shift_step]);
    }

    // 6. 每秒检查一次 NVS 防抖落盘
    if (now - s_last_nvs_flush_us >= 1000000LL) {
        s_last_nvs_flush_us = now;
        brightness_ctrl_flush_if_dirty();
        flush_face_if_dirty(now);
        flush_theme_if_dirty(now, &snap);
        flush_rot_if_dirty();
        flush_light_if_dirty();
    }
}

esp_err_t ui_manager_init(lv_display_t *disp)
{
    ESP_RETURN_ON_FALSE(disp != NULL, ESP_ERR_INVALID_ARG, TAG, "disp 为空");
    ESP_RETURN_ON_FALSE(lvgl_port_lock(0), ESP_FAIL, TAG, "获取 LVGL 锁失败");

    const uint8_t init_face = load_saved_face_idx();
    load_saved_light_theme();
    load_saved_theme();
    s_active_face = init_face;
    bsp_touch_set_unlock_cb(on_touch_unlocked_cb);

    s_scr = lv_display_get_screen_active(disp);
    lv_obj_set_style_bg_color(s_scr, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(s_scr, LV_OPA_COVER, 0);
    lv_obj_clear_flag(s_scr, LV_OBJ_FLAG_SCROLLABLE);

    // 1. 全屏无顶栏 5 页可横向滑动容器（440x1844）
    s_tileview = lv_tileview_create(s_scr);
    lv_obj_set_size(s_tileview, UI_SCREEN_W, UI_CONTENT_H);
    lv_obj_set_pos(s_tileview, 0, UI_HEADER_H);
    lv_obj_set_style_bg_color(s_tileview, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(s_tileview, LV_OPA_COVER, 0);
    lv_obj_set_scrollbar_mode(s_tileview, LV_SCROLLBAR_MODE_OFF);
    lv_obj_add_event_cb(s_tileview, on_tile_changed, LV_EVENT_VALUE_CHANGED, NULL);

    for (uint8_t i = 0; i < UI_PAGE_COUNT; i++) {
        lv_dir_t dir = LV_DIR_NONE;
        if (i > 0) dir |= LV_DIR_LEFT;
        if (i < UI_PAGE_COUNT - 1) dir |= LV_DIR_RIGHT;
        s_tiles[i] = lv_tileview_add_tile(s_tileview, i, 0, dir);
    }

    populate_all_pages();

    // 2. 顶部 2px 极克制全宽状态信号光带（零空间占用，覆盖在顶边）
    s_top_accent_bar = lv_obj_create(s_scr);
    lv_obj_set_size(s_top_accent_bar, UI_SCREEN_W, 2);
    lv_obj_set_pos(s_top_accent_bar, 0, 0);
    lv_obj_set_style_bg_color(s_top_accent_bar, s_accent_col, 0);
    lv_obj_set_style_bg_opa(s_top_accent_bar, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_top_accent_bar, 0, 0);
    lv_obj_set_style_radius(s_top_accent_bar, 0, 0);
    lv_obj_clear_flag(s_top_accent_bar, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);

    // 3. 底部 5-Tab 极简触控切换栏（01 / 02 / 03 / 04 / CTL）
    s_footer = lv_obj_create(s_scr);
    lv_obj_t *footer = s_footer;
    lv_obj_set_size(footer, UI_SCREEN_W, UI_FOOTER_H);
    lv_obj_set_pos(footer, 0, UI_SCREEN_H - UI_FOOTER_H);
    lv_obj_set_style_bg_color(footer, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(footer, LV_OPA_COVER, 0);
    lv_obj_set_style_border_color(footer, UI_COLOR_RULE, 0);
    lv_obj_set_style_border_width(footer, 1, 0);
    lv_obj_set_style_border_side(footer, LV_BORDER_SIDE_TOP, 0);
    lv_obj_set_style_radius(footer, 0, 0);
    lv_obj_set_style_pad_all(footer, 0, 0);
    lv_obj_clear_flag(footer, LV_OBJ_FLAG_SCROLLABLE);

    const int32_t tab_w = UI_SCREEN_W / UI_PAGE_COUNT; // 88px
    for (uint8_t i = 0; i < UI_PAGE_COUNT; i++) {
        lv_obj_t *hit = lv_button_create(footer);
        lv_obj_set_size(hit, tab_w, UI_FOOTER_H);
        lv_obj_set_pos(hit, i * tab_w, 0);
        lv_obj_set_style_bg_opa(hit, LV_OPA_TRANSP, 0);
        lv_obj_set_style_border_width(hit, 0, 0);
        lv_obj_set_style_radius(hit, 0, 0);
        lv_obj_set_style_shadow_width(hit, 0, 0);
        lv_obj_set_style_pad_all(hit, 0, 0);
        lv_obj_add_event_cb(hit, on_nav_btn_clicked, LV_EVENT_CLICKED, (void *)(uintptr_t)i);

        s_tab_lbls[i] = ui_create_label(hit, s_tab_labels[i], &lv_font_montserrat_16, UI_COLOR_MUTED, 3);
        lv_obj_align(s_tab_lbls[i], LV_ALIGN_CENTER, 0, -2);

        s_tab_bars[i] = lv_obj_create(hit);
        lv_obj_set_size(s_tab_bars[i], 32, 3);
        lv_obj_set_style_radius(s_tab_bars[i], 0, 0);
        lv_obj_set_style_border_width(s_tab_bars[i], 0, 0);
        lv_obj_set_style_bg_color(s_tab_bars[i], UI_COLOR_BG, 0);
        lv_obj_clear_flag(s_tab_bars[i], LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
        lv_obj_align(s_tab_bars[i], LV_ALIGN_BOTTOM_MID, 0, -10);
    }

    // 4. 创建全屏 USB OTA 升级进度浮层（默认隐藏）
    create_ota_overlay(s_scr);

    // 首次用真实快照预填充全部 5 页
    telemetry_snapshot_t init_snap = {0};
    telemetry_store_get_snapshot(&init_snap);
    page_control_sync_theme(init_snap.accent_rgb);
    page_control_sync_rot180(s_rot180);
    page_control_sync_light_theme(ui_theme_is_light());
    page_control_sync_touch_lock(false);
    face_swiss_update(&init_snap);
    face_braun_update(&init_snap);
    face_matrix_update(&init_snap);
    face_avionics_update(&init_snap);
    page_control_update(&init_snap);
    s_last_bg_sync_ver = init_snap.hist_version;
    s_last_config_ver = init_snap.config_version;

    // 恢复上次保存的表盘
    jump_to_page(init_face, LV_ANIM_OFF, false);

    // 5. 60Hz VSync 对齐本地插值与 UI 刷新定时器（16ms）
    s_last_tick_us = esp_timer_get_time();
    s_last_shift_us = s_last_tick_us;
    lv_timer_create(ui_tick_timer_cb, 16, NULL);

    lvgl_port_unlock();
    return ESP_OK;
}

void ui_manager_request_page(uint8_t page_idx)
{
    if (page_idx < UI_PAGE_COUNT) {
        atomic_store(&s_req_page, (int)page_idx);
    }
}

void ui_manager_request_brightness(uint8_t percent)
{
    if (percent <= 100) {
        atomic_store(&s_req_bl, (int)percent);
    }
}

void ui_manager_notify_theme_changed(void)
{
    atomic_store(&s_req_theme_save, true);
}

void ui_manager_request_sleep(bool sleep)
{
    atomic_store(&s_req_sleep, sleep ? 1 : 0);
}

void ui_manager_request_rot180(bool rot180)
{
    atomic_store(&s_req_rot180, rot180 ? 1 : 0);
}

void ui_manager_request_light_theme(bool light)
{
    atomic_store(&s_req_light, light ? 1 : 0);
}

void ui_manager_set_ota_progress(bool active, uint8_t pct, const char *status_text)
{
    portENTER_CRITICAL(&s_ota_ui_lock);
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
}

void ui_manager_notify_live_rx(void)
{
    atomic_store(&s_req_live_wake, true);
}
