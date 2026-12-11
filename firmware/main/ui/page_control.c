// -*- coding: utf-8 -*-
// 页面 05「CONTROL / Monolith 无卡片控制台」
// 零圆角灰盒子 · 1px 发丝线框 · 触控无级调光 · 4 套表盘一键直达 · USB 链路诊断 · 硬件铭牌

#include "page_control.h"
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
    lv_obj_t *demo_sw;
    lv_obj_t *link_status_lbl;
    lv_obj_t *link_rx_lbl;
    lv_obj_t *link_lat_lbl;
    uint8_t last_bl_pct;
    uint8_t last_face_idx;
    lv_color_t accent_col;
    page_control_select_face_cb_t on_select_face;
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
    brightness_ctrl_set(pct);
    update_bl_visuals(pct);
}

static void on_preset_clicked(lv_event_t *e)
{
    const uint8_t pct = (uint8_t)(uintptr_t)lv_event_get_user_data(e);
    brightness_ctrl_set(pct);
    page_control_sync_brightness(pct);
}

static void on_face_clicked(lv_event_t *e)
{
    const uint8_t idx = (uint8_t)(uintptr_t)lv_event_get_user_data(e);
    page_control_sync_active_face(idx);
    if (s_ui.on_select_face != NULL) {
        s_ui.on_select_face(idx);
    }
}

static void on_demo_switch_changed(lv_event_t *e)
{
    lv_obj_t *sw = lv_event_get_target(e);
    const bool checked = lv_obj_has_state(sw, LV_STATE_CHECKED);
    telemetry_store_set_demo_forced(checked);
}

static void create_spec_row(lv_obj_t *parent, int32_t y, const char *k, const char *v)
{
    lv_obj_t *kl = ui_create_label(parent, k, &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(kl, CTL_MX, y);
    lv_obj_t *vl = ui_create_label(parent, v, &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_align(vl, LV_ALIGN_TOP_RIGHT, -CTL_MX, y - 1);
    ui_create_hairline(parent, CTL_MX, y + 32, CTL_INNER_W, UI_COLOR_RULE_DIM);
}

void page_control_create(lv_obj_t *parent, page_control_select_face_cb_t on_select_face)
{
    s_ui.on_select_face = on_select_face;
    s_ui.accent_col = UI_COLOR_RED;

    lv_obj_set_style_bg_color(parent, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(parent, LV_OPA_COVER, 0);
    lv_obj_set_style_pad_all(parent, 0, 0);
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLLABLE);

    const uint8_t init_bl = brightness_ctrl_get();

    // ======================== 01 BRIGHTNESS (y: 30 .. 440) ========================
    s_ui.sec_idx_lbls[0] = ui_create_label(parent, "01", &lv_font_montserrat_14, s_ui.accent_col, 3);
    lv_obj_set_pos(s_ui.sec_idx_lbls[0], CTL_MX, 32);
    lv_obj_t *b_tit = ui_create_label(parent, "BRIGHTNESS", &lv_font_montserrat_16, UI_COLOR_WHITE, 4);
    lv_obj_set_pos(b_tit, CTL_MX + 34, 30);
    lv_obj_t *b_pwm = ui_create_label(parent, "25KHZ PWM", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_align(b_pwm, LV_ALIGN_TOP_RIGHT, -CTL_MX, 32);

    s_ui.bl_val_lbl = ui_create_label(parent, "45", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.bl_val_lbl, -3, 0);
    lv_obj_set_pos(s_ui.bl_val_lbl, CTL_MX - 2, 84);

    s_ui.bl_pct_lbl = ui_create_label(parent, "%", &lv_font_montserrat_28, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.bl_pct_lbl, s_ui.bl_val_lbl, LV_ALIGN_OUT_RIGHT_TOP, 8, 12);

    // 极简刀锋无级调光滑块
    s_ui.bl_slider = lv_slider_create(parent);
    lv_obj_set_pos(s_ui.bl_slider, CTL_MX, 224);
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

    // 4 个方正 1px 发丝线框亮度档位（单排 4 列，手指好按且极克制）
    const char *preset_names[4] = { "NIGHT", "SOFT", "DAY", "MAX" };
    const int32_t pw = 88;
    const int32_t pgap = 8;
    for (int i = 0; i < 4; i++) {
        lv_obj_t *btn = lv_button_create(parent);
        lv_obj_set_pos(btn, CTL_MX + i * (pw + pgap), 286);
        lv_obj_set_size(btn, pw, 84);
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
        lv_obj_align(pl, LV_ALIGN_TOP_MID, 0, 16);

        lv_obj_t *ps = ui_create_label(btn, preset_names[i], &lv_font_montserrat_14, UI_COLOR_DIM, 2);
        lv_obj_align(ps, LV_ALIGN_BOTTOM_MID, 0, -14);

        s_ui.preset_btns[i] = btn;
        s_ui.preset_lbls[i] = pl;
    }
    update_bl_visuals(init_bl);

    ui_create_hairline(parent, CTL_MX, 412, CTL_INNER_W, UI_COLOR_RULE);

    // ======================== 02 WATCHFACE (y: 446 .. 830) ========================
    s_ui.sec_idx_lbls[1] = ui_create_label(parent, "02", &lv_font_montserrat_14, s_ui.accent_col, 3);
    lv_obj_set_pos(s_ui.sec_idx_lbls[1], CTL_MX, 448);
    lv_obj_t *f_tit = ui_create_label(parent, "WATCHFACE", &lv_font_montserrat_16, UI_COLOR_WHITE, 4);
    lv_obj_set_pos(f_tit, CTL_MX + 34, 446);
    lv_obj_t *f_nvs = ui_create_label(parent, "AUTO NVS", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_align(f_nvs, LV_ALIGN_TOP_RIGHT, -CTL_MX, 448);

    const char *f_nums[4]  = { "01", "02", "03", "04" };
    const char *f_names[4] = { "SWISS", "BRAUN", "MATRIX", "AVIONICS" };
    const char *f_subs[4]  = { "EDITORIAL", "CALIPER", "DOT MATRIX", "HUD SPINE" };

    const int32_t fw = 182;
    const int32_t fh = 114;
    const int32_t fgap = 12;

    for (int i = 0; i < 4; i++) {
        const int col = i % 2;
        const int row = i / 2;
        lv_obj_t *btn = lv_button_create(parent);
        lv_obj_set_pos(btn, CTL_MX + col * (fw + fgap), 498 + row * (fh + fgap));
        lv_obj_set_size(btn, fw, fh);
        lv_obj_set_style_bg_color(btn, UI_COLOR_BG, 0);
        lv_obj_set_style_bg_color(btn, UI_COLOR_TRACK, LV_STATE_PRESSED);
        lv_obj_set_style_border_color(btn, UI_COLOR_RULE, 0);
        lv_obj_set_style_border_width(btn, 1, 0);
        lv_obj_set_style_radius(btn, 0, 0);
        lv_obj_set_style_shadow_width(btn, 0, 0);
        lv_obj_set_style_pad_all(btn, 16, 0);
        lv_obj_add_event_cb(btn, on_face_clicked, LV_EVENT_CLICKED, (void *)(uintptr_t)i);

        lv_obj_t *ni = ui_create_label(btn, f_nums[i], &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
        lv_obj_align(ni, LV_ALIGN_TOP_LEFT, 0, 0);

        lv_obj_t *nm = ui_create_label(btn, f_names[i], &lv_font_montserrat_20, UI_COLOR_SILVER, 3);
        lv_obj_align(nm, LV_ALIGN_LEFT_MID, 0, 4);

        lv_obj_t *ns = ui_create_label(btn, f_subs[i], &lv_font_montserrat_14, UI_COLOR_DIM, 2);
        lv_obj_align(ns, LV_ALIGN_BOTTOM_LEFT, 0, 0);

        s_ui.face_btns[i] = btn;
        s_ui.face_idx_lbls[i] = ni;
        s_ui.face_name_lbls[i] = nm;
    }

    ui_create_hairline(parent, CTL_MX, 774, CTL_INNER_W, UI_COLOR_RULE);

    // ======================== 03 TELEMETRY LINK (y: 808 .. 1180) ========================
    s_ui.sec_idx_lbls[2] = ui_create_label(parent, "03", &lv_font_montserrat_14, s_ui.accent_col, 3);
    lv_obj_set_pos(s_ui.sec_idx_lbls[2], CTL_MX, 810);
    lv_obj_t *l_tit = ui_create_label(parent, "TELEMETRY LINK", &lv_font_montserrat_16, UI_COLOR_WHITE, 4);
    lv_obj_set_pos(l_tit, CTL_MX + 34, 808);

    lv_obj_t *demo_lbl = ui_create_label(parent, "FORCE DEMO MODE", &lv_font_montserrat_20, UI_COLOR_WHITE, 1);
    lv_obj_set_pos(demo_lbl, CTL_MX, 874);

    s_ui.demo_sw = lv_switch_create(parent);
    lv_obj_set_size(s_ui.demo_sw, 68, 34);
    lv_obj_align(s_ui.demo_sw, LV_ALIGN_TOP_RIGHT, -CTL_MX, 868);
    lv_obj_set_style_bg_color(s_ui.demo_sw, UI_COLOR_TRACK, LV_PART_MAIN);
    lv_obj_set_style_radius(s_ui.demo_sw, 0, LV_PART_MAIN);
    lv_obj_set_style_bg_color(s_ui.demo_sw, UI_COLOR_RED, LV_PART_INDICATOR | LV_STATE_CHECKED);
    lv_obj_set_style_radius(s_ui.demo_sw, 0, LV_PART_INDICATOR);
    lv_obj_set_style_bg_color(s_ui.demo_sw, UI_COLOR_WHITE, LV_PART_KNOB);
    lv_obj_set_style_radius(s_ui.demo_sw, 0, LV_PART_KNOB);
    lv_obj_add_event_cb(s_ui.demo_sw, on_demo_switch_changed, LV_EVENT_VALUE_CHANGED, NULL);

    ui_create_hairline(parent, CTL_MX, 930, CTL_INNER_W, UI_COLOR_RULE_DIM);

    lv_obj_t *sk = ui_create_label(parent, "STATUS", &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(sk, CTL_MX, 956);
    s_ui.link_status_lbl = ui_create_label(parent, "DEMO / LOCAL", &lv_font_montserrat_16, UI_COLOR_WHITE, 2);
    lv_obj_align(s_ui.link_status_lbl, LV_ALIGN_TOP_RIGHT, -CTL_MX, 954);

    lv_obj_t *rk = ui_create_label(parent, "PACKETS", &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(rk, CTL_MX, 1002);
    s_ui.link_rx_lbl = ui_create_label(parent, "RX 0   ERR 0", &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.link_rx_lbl, LV_ALIGN_TOP_RIGHT, -CTL_MX, 1000);

    lv_obj_t *lk = ui_create_label(parent, "FRAME AGE", &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(lk, CTL_MX, 1048);
    s_ui.link_lat_lbl = ui_create_label(parent, "-- ms", &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.link_lat_lbl, LV_ALIGN_TOP_RIGHT, -CTL_MX, 1046);

    ui_create_hairline(parent, CTL_MX, 1114, CTL_INNER_W, UI_COLOR_RULE);

    // ======================== 04 SPECIFICATION PLATE (y: 1148 .. 1700) ========================
    s_ui.sec_idx_lbls[3] = ui_create_label(parent, "04", &lv_font_montserrat_14, s_ui.accent_col, 3);
    lv_obj_set_pos(s_ui.sec_idx_lbls[3], CTL_MX, 1150);
    lv_obj_t *s_tit = ui_create_label(parent, "SPECIFICATION", &lv_font_montserrat_16, UI_COLOR_WHITE, 4);
    lv_obj_set_pos(s_tit, CTL_MX + 34, 1148);

    create_spec_row(parent, 1212, "MCU",     "ESP32-P4X 400MHz");
    create_spec_row(parent, 1266, "DISPLAY", "440 x 1920 @ 60Hz");
    create_spec_row(parent, 1320, "PANEL",   "FL51277 RGB888");
    create_spec_row(parent, 1374, "LINK",    "USB 2.0 CDC ACM");
    create_spec_row(parent, 1428, "UI",      "MONOLITH SUITE v2.0");
    create_spec_row(parent, 1482, "STORAGE", "NVS BL + WATCHFACE");

    lv_obj_t *brand = ui_create_label(parent, "CASE SUBSCREEN // MONOLITH EDITION",
                                      &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_align(brand, LV_ALIGN_BOTTOM_MID, 0, -48);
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
    if (s_ui.demo_sw != NULL) {
        lv_obj_set_style_bg_color(s_ui.demo_sw, s_ui.accent_col, LV_PART_INDICATOR | LV_STATE_CHECKED);
    }
    page_control_sync_active_face(s_ui.last_face_idx);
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
