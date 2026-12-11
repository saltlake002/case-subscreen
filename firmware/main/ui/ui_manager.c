// -*- coding: utf-8 -*-
// Monolith 5 页仪表套件主管理器
// 0=SWISS, 1=BRAUN, 2=MATRIX, 3=AVIONICS, 4=CONTROL（带 NVS 表盘记忆）

#include "ui_manager.h"
#include "core/brightness_ctrl.h"
#include "core/telemetry_store.h"
#include "face_avionics.h"
#include "face_braun.h"
#include "face_matrix.h"
#include "face_swiss.h"
#include "page_control.h"
#include "ui_theme.h"

#include <stdatomic.h>
#include <stdio.h>

#include "esp_check.h"
#include "esp_log.h"
#include "esp_lvgl_port.h"
#include "esp_timer.h"
#include "nvs.h"

#define UI_PAGE_COUNT      5
#define UI_WATCHFACE_COUNT 4
#define NVS_NAMESPACE      "subscreen"
#define NVS_KEY_FACE       "face_idx"
#define NVS_KEY_ACCENT     "accent"
#define NVS_KEY_CPU_ALERT  "cpu_alrt"
#define NVS_KEY_GPU_ALERT  "gpu_alrt"
#define FACE_SAVE_DEBOUNCE 1500000LL

static const char *TAG = "ui_manager";
static const char *s_page_titles[UI_PAGE_COUNT] = {
    "01 / SWISS",
    "02 / BRAUN",
    "03 / MATRIX",
    "04 / HUD",
    "05 / CONTROL",
};
static const char *s_tab_labels[UI_PAGE_COUNT] = { "01", "02", "03", "04", "CTL" };

static lv_obj_t *s_tileview = NULL;
static lv_obj_t *s_tiles[UI_PAGE_COUNT] = {0};
static lv_obj_t *s_status_dot = NULL;
static lv_obj_t *s_status_lbl = NULL;
static lv_obj_t *s_title_lbl = NULL;
static lv_obj_t *s_bl_lbl = NULL;
static lv_obj_t *s_tab_lbls[UI_PAGE_COUNT] = {0};
static lv_obj_t *s_tab_bars[UI_PAGE_COUNT] = {0};

static uint8_t s_cur_page = 0;
static uint8_t s_active_face = 0;
static bool s_face_dirty = false;
static int64_t s_face_dirty_us = 0;
static bool s_theme_dirty = false;
static int64_t s_theme_dirty_us = 0;
static lv_color_t s_accent_col = {0};

// 跨线程原子请求（通信回调写原子值，LVGL 定时器 atomic_exchange 消费，彻底消除竞态）
static atomic_int s_req_page = -1;
static atomic_int s_req_bl = -1;
static atomic_bool s_req_theme_save = false;
static int64_t s_last_tick_us = 0;
static int64_t s_last_nvs_flush_us = 0;
static uint32_t s_last_bg_sync_ver = UINT32_MAX;
static uint32_t s_last_config_ver = UINT32_MAX;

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

static void update_nav_indicators(uint8_t idx, bool mark_dirty)
{
    s_cur_page = idx;
    lv_label_set_text(s_title_lbl, s_page_titles[idx]);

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
            update_nav_indicators(i, true);
            break;
        }
    }
}

static void on_nav_btn_clicked(lv_event_t *e)
{
    const uint8_t idx = (uint8_t)(uintptr_t)lv_event_get_user_data(e);
    jump_to_page(idx, LV_ANIM_ON, true);
}

static void on_control_select_face(uint8_t face_idx)
{
    if (face_idx < UI_WATCHFACE_COUNT) {
        jump_to_page(face_idx, LV_ANIM_ON, true);
    }
}

static void ui_tick_timer_cb(lv_timer_t *timer)
{
    (void)timer;
    const int64_t now = esp_timer_get_time();
    const float dt = (s_last_tick_us > 0) ? ((float)(now - s_last_tick_us) / 1000000.0f) : 0.033f;
    s_last_tick_us = now;

    // 消费跨线程页面/亮度请求（原子交换避免丢失并发请求）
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

    // 推进本地平滑插值（30Hz）
    telemetry_store_tick(dt);
    telemetry_snapshot_t snap = {0};
    telemetry_store_get_snapshot(&snap);

    const bool cfg_changed = (snap.config_version != s_last_config_ver);
    if (cfg_changed) {
        s_last_config_ver = snap.config_version;
        s_accent_col = ui_accent_color(snap.accent_rgb);
        for (uint8_t i = 0; i < UI_PAGE_COUNT; i++) {
            ui_set_bg_color_if_changed(s_tab_bars[i], (i == s_cur_page) ? s_accent_col : UI_COLOR_BG);
        }
        page_control_sync_theme(snap.accent_rgb);
    }

    // 顶部极简状态灯：LIVE 为主题信号色圆点，DEMO 为素白，WAIT 为暗灰
    if (snap.mode == TELEMETRY_MODE_LIVE) {
        ui_set_bg_color_if_changed(s_status_dot, s_accent_col);
        ui_label_set_text_if_changed(s_status_lbl, "LIVE");
        ui_set_text_color_if_changed(s_status_lbl, UI_COLOR_WHITE);
    } else if (snap.mode == TELEMETRY_MODE_DEMO) {
        ui_set_bg_color_if_changed(s_status_dot, UI_COLOR_WHITE);
        ui_label_set_text_if_changed(s_status_lbl, "DEMO");
        ui_set_text_color_if_changed(s_status_lbl, UI_COLOR_SILVER);
    } else {
        ui_set_bg_color_if_changed(s_status_dot, UI_COLOR_DIM);
        ui_label_set_text_if_changed(s_status_lbl, "WAIT");
        ui_set_text_color_if_changed(s_status_lbl, UI_COLOR_MUTED);
    }

    char bl_buf[16];
    snprintf(bl_buf, sizeof(bl_buf), "BL %u%%", brightness_ctrl_get());
    ui_label_set_text_if_changed(s_bl_lbl, bl_buf);

    // 当前可见页 30Hz 丝滑刷新；其余离屏表盘随 1Hz 历史步进或配置变更后台同步，滑动切页零闪现占位值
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

    // 每秒检查一次延迟落盘（亮度 + 当前表盘 + 主题色/预警阈值）
    if (now - s_last_nvs_flush_us >= 1000000LL) {
        s_last_nvs_flush_us = now;
        brightness_ctrl_flush_if_dirty();
        flush_face_if_dirty(now);
        flush_theme_if_dirty(now, &snap);
    }
}

esp_err_t ui_manager_init(lv_display_t *disp)
{
    ESP_RETURN_ON_FALSE(disp != NULL, ESP_ERR_INVALID_ARG, TAG, "disp 为空");
    ESP_RETURN_ON_FALSE(lvgl_port_lock(0), ESP_FAIL, TAG, "获取 LVGL 锁失败");

    const uint8_t init_face = load_saved_face_idx();
    load_saved_theme();
    s_active_face = init_face;

    lv_obj_t *scr = lv_display_get_screen_active(disp);
    lv_obj_set_style_bg_color(scr, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(scr, LV_OPA_COVER, 0);
    lv_obj_clear_flag(scr, LV_OBJ_FLAG_SCROLLABLE);

    // 1. 顶部极简 Monolith 状态栏（440x76，底部 1px 发丝线）
    lv_obj_t *header = lv_obj_create(scr);
    lv_obj_set_size(header, UI_SCREEN_W, UI_HEADER_H);
    lv_obj_set_pos(header, 0, 0);
    lv_obj_set_style_bg_color(header, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(header, LV_OPA_COVER, 0);
    lv_obj_set_style_border_color(header, UI_COLOR_RULE, 0);
    lv_obj_set_style_border_width(header, 1, 0);
    lv_obj_set_style_border_side(header, LV_BORDER_SIDE_BOTTOM, 0);
    lv_obj_set_style_radius(header, 0, 0);
    lv_obj_set_style_pad_hor(header, 28, 0);
    lv_obj_set_style_pad_ver(header, 0, 0);
    lv_obj_clear_flag(header, LV_OBJ_FLAG_SCROLLABLE);

    s_status_dot = lv_obj_create(header);
    lv_obj_set_size(s_status_dot, 10, 10);
    lv_obj_set_style_radius(s_status_dot, LV_RADIUS_CIRCLE, 0);
    lv_obj_set_style_bg_color(s_status_dot, UI_COLOR_WHITE, 0);
    lv_obj_set_style_border_width(s_status_dot, 0, 0);
    lv_obj_align(s_status_dot, LV_ALIGN_LEFT_MID, 0, 0);

    s_status_lbl = ui_create_label(header, "DEMO", &lv_font_montserrat_14, UI_COLOR_SILVER, 3);
    lv_obj_align(s_status_lbl, LV_ALIGN_LEFT_MID, 18, 0);

    s_title_lbl = ui_create_label(header, s_page_titles[init_face], &lv_font_montserrat_16, UI_COLOR_WHITE, 4);
    lv_obj_align(s_title_lbl, LV_ALIGN_CENTER, 0, 0);

    s_bl_lbl = ui_create_label(header, "BL 45%", &lv_font_montserrat_14, UI_COLOR_MUTED, 2);
    lv_obj_align(s_bl_lbl, LV_ALIGN_RIGHT_MID, 0, 0);

    // 2. 中部 5 页可横向滑动容器（4 套风格表盘 + 1 页控制台）
    s_tileview = lv_tileview_create(scr);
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

    face_swiss_create(s_tiles[0]);
    face_braun_create(s_tiles[1]);
    face_matrix_create(s_tiles[2]);
    face_avionics_create(s_tiles[3]);
    page_control_create(s_tiles[4], on_control_select_face);

    // 3. 底部 5-Tab 极简触控切换栏（01 / 02 / 03 / 04 / CTL，徕卡红激活下划线）
    lv_obj_t *footer = lv_obj_create(scr);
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

    // 首次用真实快照预填充全部 5 页，避免切页瞬间闪现占位字或空曲线
    telemetry_snapshot_t init_snap = {0};
    telemetry_store_get_snapshot(&init_snap);
    page_control_sync_theme(init_snap.accent_rgb);
    face_swiss_update(&init_snap);
    face_braun_update(&init_snap);
    face_matrix_update(&init_snap);
    face_avionics_update(&init_snap);
    page_control_update(&init_snap);
    s_last_bg_sync_ver = init_snap.hist_version;
    s_last_config_ver = init_snap.config_version;

    // 恢复上次保存的表盘
    jump_to_page(init_face, LV_ANIM_OFF, false);

    // 4. 30Hz 本地插值与 UI 刷新定时器（33ms）
    s_last_tick_us = esp_timer_get_time();
    lv_timer_create(ui_tick_timer_cb, 33, NULL);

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
