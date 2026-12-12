// -*- coding: utf-8 -*-
// 页面 05「CONTROL / Monolith v3.0 无卡片控制台」
// CIE 25kHz 无级调光 · 4 套表盘 · 180° 硬件翻转 · 触控锁 · 一键睡眠 · USB 链路 & OTA 槽位诊断

#include "page_control.h"
#include "comm/usb_ota.h"
#include "core/brightness_ctrl.h"
#include "core/telemetry_store.h"
#include "ui_theme.h"

#include <stdio.h>

#define CTL_MX      32
#define CTL_INNER_W (UI_SCREEN_W - CTL_MX * 2) // 376px

typedef struct {
    lv_obj_t *sec_idx_lbls[4];
    lv_obj_t *bl_val_lbl;
    lv_obj_t *bl_pct_lbl;
    lv_obj_t *bl_slider;
    lv_obj_t *preset_btns[4];
    lv_obj_t *preset_lbls[4];
    lv_obj_t *face_btns[4];
    lv_obj_t *face_idx_lbls[4];
    lv_obj_t *face_name_lbls[4];
    lv_obj_t *rot_sw;
    lv_obj_t *light_sw;
    lv_obj_t *lock_sw;
    lv_obj_t *demo_sw;
    lv_obj_t *sleep_btn;
    lv_obj_t *link_status_lbl;
    lv_obj_t *link_rx_lbl;
    lv_obj_t *link_lat_lbl;
    uint8_t last_bl_pct;
    uint8_t last_face_idx;
    lv_color_t accent_col;
    page_control_callbacks_t cbs;
} control_ui_t;

static control_ui_t s_ui = {0};
static const uint8_t s_presets[4] = { 15, 45, 75, 100 };

static void update_bl_visuals(uint8_t pct)
{
    s_ui.last_bl_pct = pct;
    char buf[16];
    snprintf(buf, sizeof(buf), "%u", pct);
    if (ui_label_set_text_if_changed(s_ui.bl_val_lbl, buf)) {
        lv_obj_update_layout(s_ui.bl_val_lbl);
        lv_obj_align_to(s_ui.bl_pct_lbl, s_ui.bl_val_lbl, LV_ALIGN_OUT_RIGHT_TOP, 8, 12);
    }

    for (int i = 0; i < 4; i++) {
        if (s_ui.preset_btns[i] == NULL) continue;
        const bool match = (pct == s_presets[i]);
        lv_obj_set_style_border_color(s_ui.preset_btns[i], match ? s_ui.accent_col : UI_COLOR_RULE, 0);
        lv_obj_set_style_border_width(s_ui.preset_btns[i], match ? 2 : 1, 0);
        lv_obj_set_style_text_color(s_ui.preset_lbls[i], match ? UI_COLOR_WHITE : UI_COLOR_SILVER, 0);
    }
}

static void on_slider_changed(lv_event_t *e)
{
    lv_obj_t *slider = lv_event_get_target(e);
    const uint8_t pct = (uint8_t)lv_slider_get_value(slider);
    // 手指拖动用零延迟 CIE 即时调光，最跟手
    brightness_ctrl_set_immediate(pct);
    update_bl_visuals(pct);
    if (s_ui.cbs.on_brightness_local != NULL) {
        s_ui.cbs.on_brightness_local(pct);
    }
}

static void on_preset_clicked(lv_event_t *e)
{
    const uint8_t pct = (uint8_t)(uintptr_t)lv_event_get_user_data(e);
    // 档位点击使用 180ms 硬件平滑淡入淡出
    brightness_ctrl_set(pct);
    page_control_sync_brightness(pct);
    if (s_ui.cbs.on_brightness_local != NULL) {
        s_ui.cbs.on_brightness_local(pct);
    }
}

static void on_face_clicked(lv_event_t *e)
{
    const uint8_t idx = (uint8_t)(uintptr_t)lv_event_get_user_data(e);
    page_control_sync_active_face(idx);
    if (s_ui.cbs.on_select_face != NULL) {
        s_ui.cbs.on_select_face(idx);
    }
}

static void on_rot_switch_changed(lv_event_t *e)
{
    lv_obj_t *sw = lv_event_get_target(e);
    if (s_ui.cbs.on_toggle_rot180 != NULL) {
        s_ui.cbs.on_toggle_rot180(lv_obj_has_state(sw, LV_STATE_CHECKED));
    }
}

static void on_light_switch_changed(lv_event_t *e)
{
    lv_obj_t *sw = lv_event_get_target(e);
    if (s_ui.cbs.on_toggle_light_theme != NULL) {
        s_ui.cbs.on_toggle_light_theme(lv_obj_has_state(sw, LV_STATE_CHECKED));
    }
}

static void on_lock_switch_changed(lv_event_t *e)
{
    lv_obj_t *sw = lv_event_get_target(e);
    if (s_ui.cbs.on_toggle_touch_lock != NULL) {
        s_ui.cbs.on_toggle_touch_lock(lv_obj_has_state(sw, LV_STATE_CHECKED));
    }
}

static void on_demo_switch_changed(lv_event_t *e)
{
    lv_obj_t *sw = lv_event_get_target(e);
    telemetry_store_set_demo_forced(lv_obj_has_state(sw, LV_STATE_CHECKED));
}

static void on_sleep_clicked(lv_event_t *e)
{
    (void)e;
    if (s_ui.cbs.on_sleep_now != NULL) {
        s_ui.cbs.on_sleep_now();
    }
}

static lv_obj_t *create_mono_switch(lv_obj_t *parent, int32_t y, lv_event_cb_t cb)
{
    lv_obj_t *sw = lv_switch_create(parent);
    lv_obj_set_size(sw, 68, 34);
    lv_obj_align(sw, LV_ALIGN_TOP_RIGHT, -CTL_MX, y);
    lv_obj_set_style_bg_color(sw, UI_COLOR_TRACK, LV_PART_MAIN);
    lv_obj_set_style_radius(sw, 0, LV_PART_MAIN);
    lv_obj_set_style_bg_color(sw, s_ui.accent_col, LV_PART_INDICATOR | LV_STATE_CHECKED);
    lv_obj_set_style_radius(sw, 0, LV_PART_INDICATOR);
    lv_obj_set_style_bg_color(sw, UI_COLOR_KNOB_WHITE, LV_PART_KNOB);
    lv_obj_set_style_radius(sw, 0, LV_PART_KNOB);
    lv_obj_add_event_cb(sw, cb, LV_EVENT_VALUE_CHANGED, NULL);
    return sw;
}

static void create_spec_row(lv_obj_t *parent, int32_t y, const char *k, const char *v)
{
    lv_obj_t *kl = ui_create_label(parent, k, &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(kl, CTL_MX, y);
    lv_obj_t *vl = ui_create_label(parent, v, &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_align(vl, LV_ALIGN_TOP_RIGHT, -CTL_MX, y - 1);
    ui_create_hairline(parent, CTL_MX, y + 30, CTL_INNER_W, UI_COLOR_RULE_DIM);
}

void page_control_create(lv_obj_t *parent, const page_control_callbacks_t *cbs)
{
    if (cbs != NULL) {
        s_ui.cbs = *cbs;
    }
    s_ui.accent_col = UI_COLOR_RED;

    lv_obj_set_style_bg_color(parent, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(parent, LV_OPA_COVER, 0);
    lv_obj_set_style_pad_all(parent, 0, 0);
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLLABLE);

    const uint8_t init_bl = brightness_ctrl_get();

    // ======================== 01 BRIGHTNESS (y: 28 .. 406) ========================
    s_ui.sec_idx_lbls[0] = ui_create_label(parent, "01", &lv_font_montserrat_14, s_ui.accent_col, 3);
    lv_obj_set_pos(s_ui.sec_idx_lbls[0], CTL_MX, 30);
    lv_obj_t *b_tit = ui_create_label(parent, "BRIGHTNESS", &lv_font_montserrat_16, UI_COLOR_WHITE, 4);
    lv_obj_set_pos(b_tit, CTL_MX + 34, 28);
    lv_obj_t *b_pwm = ui_create_label(parent, "CIE 25KHZ", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_align(b_pwm, LV_ALIGN_TOP_RIGHT, -CTL_MX, 30);

    s_ui.bl_val_lbl = ui_create_label(parent, "45", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.bl_val_lbl, -3, 0);
    lv_obj_set_pos(s_ui.bl_val_lbl, CTL_MX - 2, 76);

    s_ui.bl_pct_lbl = ui_create_label(parent, "%", &lv_font_montserrat_28, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.bl_pct_lbl, s_ui.bl_val_lbl, LV_ALIGN_OUT_RIGHT_TOP, 8, 12);

    s_ui.bl_slider = lv_slider_create(parent);
    lv_obj_set_pos(s_ui.bl_slider, CTL_MX, 212);
    lv_obj_set_size(s_ui.bl_slider, CTL_INNER_W, 14);
    lv_slider_set_range(s_ui.bl_slider, 5, 100);
    lv_slider_set_value(s_ui.bl_slider, init_bl < 5 ? 5 : init_bl, LV_ANIM_OFF);
    lv_obj_set_style_bg_color(s_ui.bl_slider, UI_COLOR_TRACK, LV_PART_MAIN);
    lv_obj_set_style_bg_opa(s_ui.bl_slider, LV_OPA_COVER, LV_PART_MAIN);
    lv_obj_set_style_radius(s_ui.bl_slider, 0, LV_PART_MAIN);
    lv_obj_set_style_bg_color(s_ui.bl_slider, UI_COLOR_WHITE, LV_PART_INDICATOR);
    lv_obj_set_style_radius(s_ui.bl_slider, 0, LV_PART_INDICATOR);
    lv_obj_set_style_bg_color(s_ui.bl_slider, UI_COLOR_RED, LV_PART_KNOB);
    lv_obj_set_style_radius(s_ui.bl_slider, 0, LV_PART_KNOB);
    lv_obj_set_style_pad_hor(s_ui.bl_slider, 6, LV_PART_KNOB);
    lv_obj_set_style_pad_ver(s_ui.bl_slider, 14, LV_PART_KNOB);
    lv_obj_add_event_cb(s_ui.bl_slider, on_slider_changed, LV_EVENT_VALUE_CHANGED, NULL);

    const char *preset_names[4] = { "NIGHT", "SOFT", "DAY", "MAX" };
    const int32_t pw = 88;
    const int32_t pgap = 8;
    for (int i = 0; i < 4; i++) {
        lv_obj_t *btn = lv_button_create(parent);
        lv_obj_set_pos(btn, CTL_MX + i * (pw + pgap), 270);
        lv_obj_set_size(btn, pw, 80);
        lv_obj_set_style_bg_color(btn, UI_COLOR_BG, 0);
        lv_obj_set_style_bg_color(btn, UI_COLOR_TRACK, LV_STATE_PRESSED);
        lv_obj_set_style_border_color(btn, UI_COLOR_RULE, 0);
        lv_obj_set_style_border_width(btn, 1, 0);
        lv_obj_set_style_radius(btn, 0, 0);
        lv_obj_set_style_shadow_width(btn, 0, 0);
        lv_obj_set_style_pad_all(btn, 0, 0);
        lv_obj_add_event_cb(btn, on_preset_clicked, LV_EVENT_CLICKED, (void *)(uintptr_t)s_presets[i]);

        char pbuf[8];
        snprintf(pbuf, sizeof(pbuf), "%u%%", s_presets[i]);
        lv_obj_t *pl = ui_create_label(btn, pbuf, &lv_font_montserrat_20, UI_COLOR_SILVER, 0);
        lv_obj_align(pl, LV_ALIGN_TOP_MID, 0, 14);
        lv_obj_t *ps = ui_create_label(btn, preset_names[i], &lv_font_montserrat_14, UI_COLOR_DIM, 2);
        lv_obj_align(ps, LV_ALIGN_BOTTOM_MID, 0, -12);

        s_ui.preset_btns[i] = btn;
        s_ui.preset_lbls[i] = pl;
    }
    update_bl_visuals(init_bl);
    ui_create_hairline(parent, CTL_MX, 386, CTL_INNER_W, UI_COLOR_RULE);

    // ======================== 02 WATCHFACE (y: 416 .. 730) ========================
    s_ui.sec_idx_lbls[1] = ui_create_label(parent, "02", &lv_font_montserrat_14, s_ui.accent_col, 3);
    lv_obj_set_pos(s_ui.sec_idx_lbls[1], CTL_MX, 418);
    lv_obj_t *f_tit = ui_create_label(parent, "WATCHFACE", &lv_font_montserrat_16, UI_COLOR_WHITE, 4);
    lv_obj_set_pos(f_tit, CTL_MX + 34, 416);
    lv_obj_t *f_nvs = ui_create_label(parent, "AUTO NVS", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_align(f_nvs, LV_ALIGN_TOP_RIGHT, -CTL_MX, 418);

    const char *f_nums[4]  = { "01", "02", "03", "04" };
    const char *f_names[4] = { "SWISS", "BRAUN", "MATRIX", "AVIONICS" };
    const char *f_subs[4]  = { "EDITORIAL", "CALIPER", "DOT MATRIX", "HUD SPINE" };
    const int32_t fw = 182, fh = 104, fgap = 12;

    for (int i = 0; i < 4; i++) {
        const int col = i % 2;
        const int row = i / 2;
        lv_obj_t *btn = lv_button_create(parent);
        lv_obj_set_pos(btn, CTL_MX + col * (fw + fgap), 462 + row * (fh + fgap));
        lv_obj_set_size(btn, fw, fh);
        lv_obj_set_style_bg_color(btn, UI_COLOR_BG, 0);
        lv_obj_set_style_bg_color(btn, UI_COLOR_TRACK, LV_STATE_PRESSED);
        lv_obj_set_style_border_color(btn, UI_COLOR_RULE, 0);
        lv_obj_set_style_border_width(btn, 1, 0);
        lv_obj_set_style_radius(btn, 0, 0);
        lv_obj_set_style_shadow_width(btn, 0, 0);
        lv_obj_set_style_pad_all(btn, 14, 0);
        lv_obj_add_event_cb(btn, on_face_clicked, LV_EVENT_CLICKED, (void *)(uintptr_t)i);

        lv_obj_t *ni = ui_create_label(btn, f_nums[i], &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
        lv_obj_align(ni, LV_ALIGN_TOP_LEFT, 0, 0);
        lv_obj_t *nm = ui_create_label(btn, f_names[i], &lv_font_montserrat_20, UI_COLOR_SILVER, 3);
        lv_obj_align(nm, LV_ALIGN_LEFT_MID, 0, 3);
        lv_obj_t *ns = ui_create_label(btn, f_subs[i], &lv_font_montserrat_14, UI_COLOR_DIM, 2);
        lv_obj_align(ns, LV_ALIGN_BOTTOM_LEFT, 0, 0);

        s_ui.face_btns[i] = btn;
        s_ui.face_idx_lbls[i] = ni;
        s_ui.face_name_lbls[i] = nm;
    }
    ui_create_hairline(parent, CTL_MX, 718, CTL_INNER_W, UI_COLOR_RULE);

    // ======================== 03 SYSTEM & LINK (y: 744 .. 1312) ========================
    s_ui.sec_idx_lbls[2] = ui_create_label(parent, "03", &lv_font_montserrat_14, s_ui.accent_col, 3);
    lv_obj_set_pos(s_ui.sec_idx_lbls[2], CTL_MX, 746);
    lv_obj_t *l_tit = ui_create_label(parent, "SYSTEM & LINK", &lv_font_montserrat_16, UI_COLOR_WHITE, 4);
    lv_obj_set_pos(l_tit, CTL_MX + 34, 744);

    // 白色/纯黑底色切换开关
    lv_obj_t *light_lbl = ui_create_label(parent, "WHITE THEME (PAPER)", &lv_font_montserrat_16, UI_COLOR_WHITE, 1);
    lv_obj_set_pos(light_lbl, CTL_MX, 796);
    s_ui.light_sw = create_mono_switch(parent, 788, on_light_switch_changed);
    ui_create_hairline(parent, CTL_MX, 834, CTL_INNER_W, UI_COLOR_RULE_DIM);

    // 180° 硬件倒装翻转开关
    lv_obj_t *rot_lbl = ui_create_label(parent, "FLIP 180° (PPA)", &lv_font_montserrat_16, UI_COLOR_WHITE, 2);
    lv_obj_set_pos(rot_lbl, CTL_MX, 854);
    s_ui.rot_sw = create_mono_switch(parent, 846, on_rot_switch_changed);
    ui_create_hairline(parent, CTL_MX, 892, CTL_INNER_W, UI_COLOR_RULE_DIM);

    // 触控防误触锁（长按 2 秒自动解锁）
    lv_obj_t *lock_lbl = ui_create_label(parent, "TOUCH LOCK (2S HOLD)", &lv_font_montserrat_16, UI_COLOR_WHITE, 1);
    lv_obj_set_pos(lock_lbl, CTL_MX, 912);
    s_ui.lock_sw = create_mono_switch(parent, 904, on_lock_switch_changed);
    ui_create_hairline(parent, CTL_MX, 950, CTL_INNER_W, UI_COLOR_RULE_DIM);

    // 强制离线演示开关
    lv_obj_t *demo_lbl = ui_create_label(parent, "FORCE DEMO MODE", &lv_font_montserrat_16, UI_COLOR_WHITE, 1);
    lv_obj_set_pos(demo_lbl, CTL_MX, 970);
    s_ui.demo_sw = create_mono_switch(parent, 962, on_demo_switch_changed);
    ui_create_hairline(parent, CTL_MX, 1008, CTL_INNER_W, UI_COLOR_RULE_DIM);

    // 一键息屏按钮（轻触屏幕任意位置唤醒）
    s_ui.sleep_btn = lv_button_create(parent);
    lv_obj_set_pos(s_ui.sleep_btn, CTL_MX, 1026);
    lv_obj_set_size(s_ui.sleep_btn, CTL_INNER_W, 52);
    lv_obj_set_style_bg_color(s_ui.sleep_btn, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_color(s_ui.sleep_btn, UI_COLOR_TRACK, LV_STATE_PRESSED);
    lv_obj_set_style_border_color(s_ui.sleep_btn, UI_COLOR_RULE, 0);
    lv_obj_set_style_border_width(s_ui.sleep_btn, 1, 0);
    lv_obj_set_style_radius(s_ui.sleep_btn, 0, 0);
    lv_obj_set_style_shadow_width(s_ui.sleep_btn, 0, 0);
    lv_obj_add_event_cb(s_ui.sleep_btn, on_sleep_clicked, LV_EVENT_CLICKED, NULL);
    lv_obj_t *sl_txt = ui_create_label(s_ui.sleep_btn, "SLEEP DISPLAY  ·  TAP TO WAKE",
                                       &lv_font_montserrat_14, UI_COLOR_SILVER, 2);
    lv_obj_align(sl_txt, LV_ALIGN_CENTER, 0, 0);

    // 实时链路状态
    lv_obj_t *sk = ui_create_label(parent, "STATUS", &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(sk, CTL_MX, 1102);
    s_ui.link_status_lbl = ui_create_label(parent, "DEMO / LOCAL", &lv_font_montserrat_16, UI_COLOR_WHITE, 2);
    lv_obj_align(s_ui.link_status_lbl, LV_ALIGN_TOP_RIGHT, -CTL_MX, 1100);

    lv_obj_t *rk = ui_create_label(parent, "PACKETS", &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(rk, CTL_MX, 1144);
    s_ui.link_rx_lbl = ui_create_label(parent, "RX 0   ERR 0", &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.link_rx_lbl, LV_ALIGN_TOP_RIGHT, -CTL_MX, 1142);

    lv_obj_t *lk = ui_create_label(parent, "FRAME AGE", &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(lk, CTL_MX, 1186);
    s_ui.link_lat_lbl = ui_create_label(parent, "-- ms", &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.link_lat_lbl, LV_ALIGN_TOP_RIGHT, -CTL_MX, 1184);

    ui_create_hairline(parent, CTL_MX, 1236, CTL_INNER_W, UI_COLOR_RULE);

    // ======================== 04 SPECIFICATION PLATE (y: 1264 .. 1796) ========================
    s_ui.sec_idx_lbls[3] = ui_create_label(parent, "04", &lv_font_montserrat_14, s_ui.accent_col, 3);
    lv_obj_set_pos(s_ui.sec_idx_lbls[3], CTL_MX, 1266);
    lv_obj_t *s_tit = ui_create_label(parent, "SPECIFICATION", &lv_font_montserrat_16, UI_COLOR_WHITE, 4);
    lv_obj_set_pos(s_tit, CTL_MX + 34, 1264);

    char ota_buf[32];
    snprintf(ota_buf, sizeof(ota_buf), "USB OTA (%s)", usb_ota_running_partition_label());

    create_spec_row(parent, 1320, "MCU",     "ESP32-P4 rev3 · 400MHz");
    create_spec_row(parent, 1370, "DISPLAY", "440 x 1920 @ 60Hz PPA");
    create_spec_row(parent, 1420, "PANEL",   "FL51277 RGB888 CIE");
    create_spec_row(parent, 1470, "LINK",    "USB 2.0 HS CDC ACM");
    create_spec_row(parent, 1520, "UI",      "MONOLITH SUITE v3.0");
    create_spec_row(parent, 1570, "UPDATE",  ota_buf);

    lv_obj_t *brand = ui_create_label(parent, "CASE SUBSCREEN // MONOLITH v3.0",
                                      &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_align(brand, LV_ALIGN_BOTTOM_MID, 0, -40);
}

void page_control_sync_brightness(uint8_t percent)
{
    if (s_ui.bl_slider != NULL) {
        lv_slider_set_value(s_ui.bl_slider, percent < 5 ? 5 : percent, LV_ANIM_OFF);
        update_bl_visuals(percent);
    }
}

void page_control_sync_active_face(uint8_t face_idx)
{
    s_ui.last_face_idx = face_idx;
    for (int i = 0; i < 4; i++) {
        if (s_ui.face_btns[i] == NULL) continue;
        const bool active = ((uint8_t)i == face_idx);
        lv_obj_set_style_border_color(s_ui.face_btns[i], active ? s_ui.accent_col : UI_COLOR_RULE, 0);
        lv_obj_set_style_border_width(s_ui.face_btns[i], active ? 2 : 1, 0);
        lv_obj_set_style_text_color(s_ui.face_idx_lbls[i], active ? s_ui.accent_col : UI_COLOR_MUTED, 0);
        lv_obj_set_style_text_color(s_ui.face_name_lbls[i], active ? UI_COLOR_WHITE : UI_COLOR_SILVER, 0);
    }
}

void page_control_sync_theme(uint32_t accent_rgb)
{
    s_ui.accent_col = ui_accent_color(accent_rgb);
    for (int i = 0; i < 4; i++) {
        if (s_ui.sec_idx_lbls[i] != NULL) {
            ui_set_text_color_if_changed(s_ui.sec_idx_lbls[i], s_ui.accent_col);
        }
    }
    if (s_ui.bl_slider != NULL) {
        lv_obj_set_style_bg_color(s_ui.bl_slider, s_ui.accent_col, LV_PART_KNOB);
        update_bl_visuals(s_ui.last_bl_pct);
    }
    if (s_ui.rot_sw != NULL) {
        lv_obj_set_style_bg_color(s_ui.rot_sw, s_ui.accent_col, LV_PART_INDICATOR | LV_STATE_CHECKED);
    }
    if (s_ui.light_sw != NULL) {
        lv_obj_set_style_bg_color(s_ui.light_sw, s_ui.accent_col, LV_PART_INDICATOR | LV_STATE_CHECKED);
    }
    if (s_ui.lock_sw != NULL) {
        lv_obj_set_style_bg_color(s_ui.lock_sw, s_ui.accent_col, LV_PART_INDICATOR | LV_STATE_CHECKED);
    }
    if (s_ui.demo_sw != NULL) {
        lv_obj_set_style_bg_color(s_ui.demo_sw, s_ui.accent_col, LV_PART_INDICATOR | LV_STATE_CHECKED);
    }
    page_control_sync_active_face(s_ui.last_face_idx);
}

void page_control_sync_rot180(bool rot180)
{
    if (s_ui.rot_sw == NULL) return;
    if (rot180) {
        lv_obj_add_state(s_ui.rot_sw, LV_STATE_CHECKED);
    } else {
        lv_obj_clear_state(s_ui.rot_sw, LV_STATE_CHECKED);
    }
}

void page_control_sync_light_theme(bool light)
{
    if (s_ui.light_sw == NULL) return;
    if (light) {
        lv_obj_add_state(s_ui.light_sw, LV_STATE_CHECKED);
    } else {
        lv_obj_clear_state(s_ui.light_sw, LV_STATE_CHECKED);
    }
}

void page_control_sync_touch_lock(bool locked)
{
    if (s_ui.lock_sw == NULL) return;
    if (locked) {
        lv_obj_add_state(s_ui.lock_sw, LV_STATE_CHECKED);
    } else {
        lv_obj_clear_state(s_ui.lock_sw, LV_STATE_CHECKED);
    }
}

void page_control_update(const telemetry_snapshot_t *snap)
{
    if (s_ui.link_status_lbl == NULL) {
        return;
    }

    if (snap->mode == TELEMETRY_MODE_LIVE) {
        ui_label_set_text_if_changed(s_ui.link_status_lbl, "LIVE / USB");
        ui_set_text_color_if_changed(s_ui.link_status_lbl, s_ui.accent_col);
    } else if (snap->mode == TELEMETRY_MODE_DEMO) {
        ui_label_set_text_if_changed(s_ui.link_status_lbl, "DEMO / LOCAL");
        ui_set_text_color_if_changed(s_ui.link_status_lbl, UI_COLOR_WHITE);
    } else {
        ui_label_set_text_if_changed(s_ui.link_status_lbl, "WAIT / NO SIG");
        ui_set_text_color_if_changed(s_ui.link_status_lbl, UI_COLOR_MUTED);
    }

    char buf[48];
    snprintf(buf, sizeof(buf), "RX %lu   ERR %lu",
             (unsigned long)snap->rx_packets,
             (unsigned long)snap->rx_errors);
    ui_label_set_text_if_changed(s_ui.link_rx_lbl, buf);

    if (snap->rx_packets > 0) {
        snprintf(buf, sizeof(buf), "%lu ms", (unsigned long)snap->age_ms);
    } else {
        snprintf(buf, sizeof(buf), "-- ms");
    }
    ui_label_set_text_if_changed(s_ui.link_lat_lbl, buf);
}
