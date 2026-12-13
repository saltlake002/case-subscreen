// -*- coding: utf-8 -*-
// 模态 04「PAD / Teenage Engineering EP-133 × Braun ET66 无缝细线矩阵键盘 + 径向计时番茄钟」
// 440x1844 瑞士网格无卡片美学：
//   · 01 CHRONOGRAPH：60 刻度径向圆环番茄钟 + 紧凑分段时长芯片 + 实心信号色 START 键
//   · 02 MACRO MATRIX：无缝 1px 极细线 2x5 机械按键矩阵（激活/静音键整格反色为徕卡红/主题色块，高对比度冲击）
//   · 03 底部瑞士无边框遥测微条

#include "mode_pad.h"
#include "ui_theme.h"

#include <math.h>
#include <stdio.h>
#include <string.h>

#include "esp_timer.h"

#define PAD_MX       32
#define PAD_INNER_W  (UI_SCREEN_W - PAD_MX * 2) // 376px
#define PAD_KEY_CNT  10

typedef enum {
    POMO_IDLE = 0,
    POMO_RUNNING,
    POMO_PAUSED,
    POMO_DONE,
} pomo_state_t;

typedef struct {
    uint8_t lit_ticks; // 0..60
    lv_color_t accent;
    bool alarming;
} pomo_ring_state_t;

typedef struct {
    mode_pad_callbacks_t cbs;

    lv_obj_t *idx_lbls[2];
    lv_obj_t *pomo_state_lbl;
    lv_obj_t *pomo_ring_obj;
    pomo_ring_state_t ring_st;
    lv_obj_t *pomo_ring_lbl;
    lv_obj_t *pomo_time_lbl;
    lv_obj_t *pomo_preset_btns[4];
    lv_obj_t *pomo_preset_lbls[4];
    lv_obj_t *pomo_start_btn;
    lv_obj_t *pomo_start_lbl;

    lv_obj_t *toast_lbl;
    lv_obj_t *key_btns[PAD_KEY_CNT];
    lv_obj_t *key_num_lbls[PAD_KEY_CNT];
    lv_obj_t *key_icon_lbls[PAD_KEY_CNT];
    lv_obj_t *key_title_lbls[PAD_KEY_CNT];
    lv_obj_t *key_sub_lbls[PAD_KEY_CNT];
    lv_obj_t *key_leds[PAD_KEY_CNT];

    lv_obj_t *foot_cpu;
    lv_obj_t *foot_gpu;
    lv_obj_t *foot_pwr;
    lv_obj_t *foot_w_unit;

    uint32_t last_cfg_ver;
    uint32_t last_pad_ver;
    int64_t toast_until_us;
} pad_ui_t;

static pad_ui_t s_ui = {0};

static pomo_state_t s_pomo_state = POMO_IDLE;
static uint32_t s_pomo_total_sec = 25U * 60U;
static float s_pomo_rem_sec = 25.0f * 60.0f;
static uint8_t s_pomo_preset_idx = 1;
static const uint16_t s_pomo_presets_min[4] = { 15, 25, 45, 60 };
static lv_color_t s_cur_accent = {0};

static void show_toast(const char *msg)
{
    if (s_ui.toast_lbl == NULL || msg == NULL) return;
    ui_label_set_text_if_changed(s_ui.toast_lbl, msg);
    ui_set_text_color_if_changed(s_ui.toast_lbl, s_cur_accent);
    s_ui.toast_until_us = esp_timer_get_time() + 2600000LL;
}

static void on_pomo_ring_draw(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    pomo_ring_state_t *st = (pomo_ring_state_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t c;
    lv_obj_get_coords(obj, &c);
    const float cx = (float)(c.x1 + c.x2) * 0.5f;
    const float cy = (float)(c.y1 + c.y2) * 0.5f;

    lv_draw_line_dsc_t ld;
    lv_draw_line_dsc_init(&ld);
    const lv_color_t active_col = st->alarming ? UI_COLOR_RED : st->accent;

    for (int i = 0; i < 60; i++) {
        const float ang = ((float)i * 6.2831853f / 60.0f) - 1.5707963f;
        const bool major = (i % 5 == 0);
        const float r_out = 78.0f;
        const float r_in = major ? 63.0f : 70.0f;
        const bool lit = (i < (int)st->lit_ticks);
        ld.width = major ? 2 : 1;
        ld.color = lit ? (major ? active_col : UI_COLOR_WHITE) : UI_COLOR_RULE;
        ld.p1.x = cx + cosf(ang) * r_in;
        ld.p1.y = cy + sinf(ang) * r_in;
        ld.p2.x = cx + cosf(ang) * r_out;
        ld.p2.y = cy + sinf(ang) * r_out;
        lv_draw_line(layer, &ld);
    }

    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = LV_RADIUS_CIRCLE;
    rd.bg_opa = LV_OPA_COVER;
    rd.bg_color = active_col;
    lv_area_t dot = { (int32_t)cx - 4, (int32_t)cy - 4, (int32_t)cx + 4, (int32_t)cy + 4 };
    lv_draw_rect(layer, &rd, &dot);
}

static void sync_pomo_ui(void)
{
    if (s_ui.pomo_time_lbl == NULL) return;

    const uint32_t rem_i = (s_pomo_rem_sec > 0.0f) ? (uint32_t)ceilf(s_pomo_rem_sec) : 0U;
    char tbuf[16];
    snprintf(tbuf, sizeof(tbuf), "%02u:%02u", (unsigned)(rem_i / 60U), (unsigned)(rem_i % 60U));
    ui_label_set_text_if_changed(s_ui.pomo_time_lbl, tbuf);

    char mbuf[8];
    snprintf(mbuf, sizeof(mbuf), "%uM", (unsigned)s_pomo_presets_min[s_pomo_preset_idx]);
    ui_label_set_text_if_changed(s_ui.pomo_ring_lbl, mbuf);

    const char *st_txt = "READY";
    lv_color_t st_col = UI_COLOR_DIM;
    const char *btn_txt = "START FOCUS";
    if (s_pomo_state == POMO_RUNNING) {
        st_txt = "ACTIVE";
        st_col = s_cur_accent;
        btn_txt = "PAUSE FOCUS";
    } else if (s_pomo_state == POMO_PAUSED) {
        st_txt = "PAUSED";
        st_col = UI_COLOR_SILVER;
        btn_txt = "RESUME FOCUS";
    } else if (s_pomo_state == POMO_DONE) {
        st_txt = "COMPLETE";
        st_col = UI_COLOR_RED;
        btn_txt = "START AGAIN";
    }
    ui_label_set_text_if_changed(s_ui.pomo_state_lbl, st_txt);
    ui_set_text_color_if_changed(s_ui.pomo_state_lbl, st_col);
    ui_set_text_color_if_changed(s_ui.pomo_time_lbl, (s_pomo_state == POMO_DONE) ? UI_COLOR_RED : UI_COLOR_WHITE);
    ui_label_set_text_if_changed(s_ui.pomo_start_lbl, btn_txt);

    const float frac = (s_pomo_total_sec > 0) ? (s_pomo_rem_sec / (float)s_pomo_total_sec) : 0.0f;
    uint8_t lit = (uint8_t)lroundf((frac < 0.0f ? 0.0f : (frac > 1.0f ? 1.0f : frac)) * 60.0f);
    if (s_pomo_state == POMO_IDLE) lit = (uint8_t)s_pomo_presets_min[s_pomo_preset_idx];
    const bool alarming = (s_pomo_state == POMO_DONE);
    if (s_ui.ring_st.lit_ticks != lit || s_ui.ring_st.alarming != alarming) {
        s_ui.ring_st.lit_ticks = lit;
        s_ui.ring_st.alarming = alarming;
        lv_obj_invalidate(s_ui.pomo_ring_obj);
    }

    for (uint8_t i = 0; i < 4; i++) {
        const bool sel = (i == s_pomo_preset_idx);
        lv_obj_set_style_bg_color(s_ui.pomo_preset_btns[i], sel ? s_cur_accent : UI_COLOR_BG, 0);
        lv_obj_set_style_border_color(s_ui.pomo_preset_btns[i], sel ? s_cur_accent : UI_COLOR_RULE, 0);
        ui_set_text_color_if_changed(s_ui.pomo_preset_lbls[i], sel ? lv_color_hex(0xFFFFFF) : UI_COLOR_MUTED);
    }
}

static void on_pomo_preset_clicked(lv_event_t *e)
{
    const uint8_t idx = (uint8_t)(uintptr_t)lv_event_get_user_data(e);
    if (idx >= 4) return;
    s_pomo_preset_idx = idx;
    s_pomo_total_sec = (uint32_t)s_pomo_presets_min[idx] * 60U;
    s_pomo_rem_sec = (float)s_pomo_total_sec;
    s_pomo_state = POMO_IDLE;
    sync_pomo_ui();
}

static void on_pomo_start_clicked(lv_event_t *e)
{
    (void)e;
    if (s_pomo_state == POMO_RUNNING) {
        s_pomo_state = POMO_PAUSED;
    } else if (s_pomo_state == POMO_DONE) {
        s_pomo_rem_sec = (float)s_pomo_total_sec;
        s_pomo_state = POMO_RUNNING;
    } else {
        if (s_pomo_rem_sec <= 0.5f) s_pomo_rem_sec = (float)s_pomo_total_sec;
        s_pomo_state = POMO_RUNNING;
    }
    sync_pomo_ui();
}

static void on_pomo_reset_clicked(lv_event_t *e)
{
    (void)e;
    s_pomo_state = POMO_IDLE;
    s_pomo_rem_sec = (float)s_pomo_total_sec;
    sync_pomo_ui();
}

static void on_macro_key_clicked(lv_event_t *e)
{
    const uint8_t k = (uint8_t)(uintptr_t)lv_event_get_user_data(e);
    if (k >= PAD_KEY_CNT) return;

    pad_status_t pst = {0};
    pad_store_get(&pst);
    if (pst.slots[k].custom) {
        char cmd[24];
        snprintf(cmd, sizeof(cmd), "PAD_SLOT,%u", (unsigned)k);
        show_toast(pst.slots[k].title);
        if (s_ui.cbs.on_action) s_ui.cbs.on_action(cmd);
        return;
    }

    switch (k) {
        case 0:
            show_toast("SWITCHING AUDIO OUT...");
            if (s_ui.cbs.on_action) s_ui.cbs.on_action("PAD_AUDIO_NEXT");
            break;
        case 1:
            pad_store_invalidate_mic();
            show_toast("CHECKING MIC...");
            if (s_ui.cbs.on_action) s_ui.cbs.on_action("PAD_MIC_MUTE");
            break;
        case 2:
            show_toast("SNIPPING TOOL");
            if (s_ui.cbs.on_action) s_ui.cbs.on_action("PAD_SNIP");
            break;
        case 3:
            show_toast("TOGGLE DESKTOP");
            if (s_ui.cbs.on_action) s_ui.cbs.on_action("PAD_DESKTOP");
            break;
        case 4:
            show_toast("TASK MANAGER");
            if (s_ui.cbs.on_action) s_ui.cbs.on_action("PAD_TASKMGR");
            break;
        case 5:
            show_toast("GAME BAR CAPTURE");
            if (s_ui.cbs.on_action) s_ui.cbs.on_action("PAD_GAMEBAR");
            break;
        case 6:
            pad_store_toggle_local_power();
            show_toast("SWITCHING POWER PLAN...");
            if (s_ui.cbs.on_action) s_ui.cbs.on_action("PAD_POWER_PLAN");
            break;
        case 7:
            show_toast("THEME SWITCHED");
            if (s_ui.cbs.on_toggle_theme) s_ui.cbs.on_toggle_theme();
            break;
        case 8:
            show_toast("LOCKING WINDOWS...");
            if (s_ui.cbs.on_action) s_ui.cbs.on_action("PAD_LOCK_PC");
            break;
        case 9:
            if (s_ui.cbs.on_sleep_now) s_ui.cbs.on_sleep_now();
            break;
        default:
            break;
    }
}

static void style_key_inverted(uint8_t idx, bool inverted, lv_color_t bg_col, lv_color_t led_col, lv_color_t ico_normal)
{
    lv_color_t pure_w = lv_color_hex(0xFFFFFF);
    lv_obj_set_style_bg_color(s_ui.key_btns[idx], inverted ? bg_col : UI_COLOR_BG, 0);
    ui_set_text_color_if_changed(s_ui.key_num_lbls[idx], inverted ? pure_w : UI_COLOR_DIM);
    ui_set_text_color_if_changed(s_ui.key_icon_lbls[idx], inverted ? pure_w : ico_normal);
    ui_set_text_color_if_changed(s_ui.key_title_lbls[idx], inverted ? pure_w : UI_COLOR_WHITE);
    ui_set_text_color_if_changed(s_ui.key_sub_lbls[idx], inverted ? pure_w : UI_COLOR_MUTED);
    ui_set_bg_color_if_changed(s_ui.key_leds[idx], inverted ? pure_w : led_col);
}

void mode_pad_create(lv_obj_t *parent, const mode_pad_callbacks_t *cbs)
{
    memset(&s_ui, 0, sizeof(s_ui));
    if (cbs != NULL) s_ui.cbs = *cbs;
    s_ui.last_cfg_ver = UINT32_MAX;
    s_ui.last_pad_ver = UINT32_MAX;
    s_cur_accent = UI_COLOR_RED;

    lv_obj_set_style_bg_color(parent, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(parent, LV_OPA_COVER, 0);
    lv_obj_set_style_pad_all(parent, 0, 0);
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLLABLE);

    // ======================== 01 RADIAL CHRONOGRAPH POMODORO (y: 26..398) ========================
    s_ui.idx_lbls[0] = ui_create_label(parent, "01", &lv_font_montserrat_14, UI_COLOR_RED, 1);
    lv_obj_set_pos(s_ui.idx_lbls[0], PAD_MX, 26);

    lv_obj_t *pk = ui_create_label(parent, "CHRONOGRAPH // FOCUS", &lv_font_montserrat_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(pk, PAD_MX + 30, 26);

    s_ui.pomo_state_lbl = ui_create_label(parent, "READY", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_align(s_ui.pomo_state_lbl, LV_ALIGN_TOP_RIGHT, -PAD_MX, 26);

    // 左侧 60 刻度径向番茄钟圆环
    s_ui.ring_st.accent = UI_COLOR_RED;
    s_ui.ring_st.lit_ticks = 25;
    s_ui.pomo_ring_obj = lv_obj_create(parent);
    lv_obj_set_pos(s_ui.pomo_ring_obj, PAD_MX + 4, 96);
    lv_obj_set_size(s_ui.pomo_ring_obj, 160, 160);
    lv_obj_set_style_bg_opa(s_ui.pomo_ring_obj, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(s_ui.pomo_ring_obj, 0, 0);
    lv_obj_set_style_pad_all(s_ui.pomo_ring_obj, 0, 0);
    lv_obj_clear_flag(s_ui.pomo_ring_obj, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(s_ui.pomo_ring_obj, on_pomo_ring_draw, LV_EVENT_DRAW_POST, &s_ui.ring_st);

    s_ui.pomo_ring_lbl = ui_create_label(s_ui.pomo_ring_obj, "25M", &lv_font_montserrat_14, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.pomo_ring_lbl, LV_ALIGN_CENTER, 0, 24);

    // 右侧大数字 + 4 档分段时长选择
    const int32_t rx = PAD_MX + 190;
    s_ui.pomo_time_lbl = ui_create_label(parent, "25:00", &font_monolith_44, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_ui.pomo_time_lbl, rx, 114);

    lv_obj_t *ik = ui_create_label(parent, "FOCUS INTERVAL", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(ik, rx, 178);

    static const char *p_names[4] = { "15", "25", "45", "60" };
    for (uint8_t i = 0; i < 4; i++) {
        lv_obj_t *b = lv_button_create(parent);
        lv_obj_set_pos(b, rx + (int32_t)i * 47, 214);
        lv_obj_set_size(b, 42, 34);
        lv_obj_set_style_radius(b, 0, 0);
        lv_obj_set_style_bg_color(b, UI_COLOR_BG, 0);
        lv_obj_set_style_bg_opa(b, LV_OPA_COVER, 0);
        lv_obj_set_style_border_width(b, 1, 0);
        lv_obj_set_style_border_color(b, UI_COLOR_RULE, 0);
        lv_obj_set_style_shadow_width(b, 0, 0);
        lv_obj_set_style_pad_all(b, 0, 0);
        lv_obj_add_event_cb(b, on_pomo_preset_clicked, LV_EVENT_CLICKED, (void *)(uintptr_t)i);

        s_ui.pomo_preset_btns[i] = b;
        s_ui.pomo_preset_lbls[i] = ui_create_label(b, p_names[i], &lv_font_montserrat_14, UI_COLOR_MUTED, 1);
        lv_obj_center(s_ui.pomo_preset_lbls[i]);
    }

    // 实心信号色 START FOCUS + 细线 RESET
    s_ui.pomo_start_btn = lv_button_create(parent);
    lv_obj_set_pos(s_ui.pomo_start_btn, PAD_MX, 300);
    lv_obj_set_size(s_ui.pomo_start_btn, 240, 64);
    lv_obj_set_style_radius(s_ui.pomo_start_btn, 6, 0);
    lv_obj_set_style_bg_color(s_ui.pomo_start_btn, UI_COLOR_RED, 0);
    lv_obj_set_style_bg_opa(s_ui.pomo_start_btn, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_ui.pomo_start_btn, 0, 0);
    lv_obj_set_style_shadow_width(s_ui.pomo_start_btn, 0, 0);
    lv_obj_add_event_cb(s_ui.pomo_start_btn, on_pomo_start_clicked, LV_EVENT_CLICKED, NULL);
    s_ui.pomo_start_lbl = ui_create_label(s_ui.pomo_start_btn, "START FOCUS", &lv_font_montserrat_16, lv_color_hex(0xFFFFFF), 2);
    lv_obj_center(s_ui.pomo_start_lbl);

    lv_obj_t *reset_btn = lv_button_create(parent);
    lv_obj_set_pos(reset_btn, PAD_MX + 252, 300);
    lv_obj_set_size(reset_btn, 124, 64);
    lv_obj_set_style_radius(reset_btn, 6, 0);
    lv_obj_set_style_bg_color(reset_btn, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_color(reset_btn, UI_COLOR_TRACK, LV_STATE_PRESSED);
    lv_obj_set_style_border_width(reset_btn, 1, 0);
    lv_obj_set_style_border_color(reset_btn, UI_COLOR_RULE, 0);
    lv_obj_set_style_shadow_width(reset_btn, 0, 0);
    lv_obj_add_event_cb(reset_btn, on_pomo_reset_clicked, LV_EVENT_CLICKED, NULL);
    lv_obj_t *rl = ui_create_label(reset_btn, "RESET", &lv_font_montserrat_16, UI_COLOR_SILVER, 2);
    lv_obj_center(rl);

    ui_create_hairline(parent, PAD_MX, 398, PAD_INNER_W, UI_COLOR_RULE);

    // ======================== 02 SEAMLESS SWISS HAIRLINE 2x5 MATRIX (y: 424..1628) ========================
    s_ui.idx_lbls[1] = ui_create_label(parent, "02", &lv_font_montserrat_14, UI_COLOR_RED, 1);
    lv_obj_set_pos(s_ui.idx_lbls[1], PAD_MX, 424);

    lv_obj_t *mk = ui_create_label(parent, "MACRO MATRIX // 2x5", &lv_font_montserrat_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(mk, PAD_MX + 30, 424);

    s_ui.toast_lbl = ui_create_label(parent, "2x5 DECK", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_align(s_ui.toast_lbl, LV_ALIGN_TOP_RIGHT, -PAD_MX, 424);

    static const char *k_nums[PAD_KEY_CNT] = { "01", "02", "03", "04", "05", "06", "07", "08", "09", "10" };
    static const char *k_icons[PAD_KEY_CNT] = {
        LV_SYMBOL_VOLUME_MAX, LV_SYMBOL_MUTE,
        LV_SYMBOL_IMAGE,      LV_SYMBOL_HOME,
        LV_SYMBOL_LIST,       LV_SYMBOL_VIDEO,
        LV_SYMBOL_CHARGE,     LV_SYMBOL_EYE_OPEN,
        LV_SYMBOL_POWER,      LV_SYMBOL_MINUS,
    };

    // 无缝瑞士极细线网格（x: 32..408, y: 468..1628, 每格 188x232，零圆角零缝隙）
    const int32_t kw = 188;
    const int32_t kh = 232;
    for (uint8_t i = 0; i < PAD_KEY_CNT; i++) {
        const int32_t col = i % 2;
        const int32_t row = i / 2;
        const int32_t x = PAD_MX + col * kw;
        const int32_t y = 468 + row * kh;

        lv_obj_t *btn = lv_button_create(parent);
        lv_obj_set_pos(btn, x, y);
        lv_obj_set_size(btn, kw, kh);
        lv_obj_set_style_radius(btn, 0, 0);
        lv_obj_set_style_bg_color(btn, UI_COLOR_BG, 0);
        lv_obj_set_style_bg_opa(btn, LV_OPA_COVER, 0);
        lv_obj_set_style_bg_color(btn, UI_COLOR_SURFACE_HI, LV_STATE_PRESSED);
        lv_obj_set_style_border_width(btn, 1, 0);
        lv_obj_set_style_border_color(btn, UI_COLOR_RULE, 0);
        lv_obj_set_style_shadow_width(btn, 0, 0);
        lv_obj_set_style_pad_all(btn, 0, 0);
        lv_obj_add_event_cb(btn, on_macro_key_clicked, LV_EVENT_CLICKED, (void *)(uintptr_t)i);

        lv_obj_t *idx_l = ui_create_label(btn, k_nums[i], &lv_font_montserrat_14, UI_COLOR_DIM, 2);
        lv_obj_set_pos(idx_l, 18, 18);

        lv_obj_t *led = lv_obj_create(btn);
        lv_obj_set_pos(led, kw - 24, 20);
        lv_obj_set_size(led, 8, 8);
        lv_obj_set_style_radius(led, LV_RADIUS_CIRCLE, 0);
        lv_obj_set_style_bg_color(led, UI_COLOR_TRACK, 0);
        lv_obj_set_style_bg_opa(led, LV_OPA_COVER, 0);
        lv_obj_set_style_border_width(led, 0, 0);
        lv_obj_clear_flag(led, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);

        lv_obj_t *ico = ui_create_label(btn, k_icons[i], &lv_font_montserrat_28, UI_COLOR_SILVER, 0);
        lv_obj_set_pos(ico, 18, 66);

        lv_obj_t *ttl = ui_create_label(btn, "KEY", &lv_font_montserrat_20, UI_COLOR_WHITE, 1);
        lv_obj_set_pos(ttl, 18, 132);

        lv_obj_t *sub = ui_create_label(btn, "", &lv_font_montserrat_14, UI_COLOR_MUTED, 1);
        lv_obj_set_pos(sub, 18, 174);
        lv_obj_set_width(sub, kw - 32);
        lv_label_set_long_mode(sub, LV_LABEL_LONG_DOT);

        s_ui.key_btns[i] = btn;
        s_ui.key_num_lbls[i] = idx_l;
        s_ui.key_icon_lbls[i] = ico;
        s_ui.key_title_lbls[i] = ttl;
        s_ui.key_sub_lbls[i] = sub;
        s_ui.key_leds[i] = led;
    }

    // ======================== 03 BORDERLESS SWISS TELEMETRY FOOTER ========================
    ui_create_hairline(parent, PAD_MX, 1680, PAD_INNER_W, UI_COLOR_RULE);
    lv_obj_t *fc_k = ui_create_label(parent, "CPU", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(fc_k, PAD_MX, 1702);
    s_ui.foot_cpu = ui_create_label(parent, "--C", &lv_font_montserrat_28, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_ui.foot_cpu, PAD_MX, 1728);

    lv_obj_t *v1 = lv_obj_create(parent);
    lv_obj_set_pos(v1, PAD_MX + 124, 1706);
    lv_obj_set_size(v1, 1, 56);
    lv_obj_set_style_bg_color(v1, UI_COLOR_RULE_DIM, 0);
    lv_obj_set_style_bg_opa(v1, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(v1, 0, 0);

    lv_obj_t *fg_k = ui_create_label(parent, "GPU", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(fg_k, PAD_MX + 140, 1702);
    s_ui.foot_gpu = ui_create_label(parent, "--C", &lv_font_montserrat_28, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_ui.foot_gpu, PAD_MX + 140, 1728);

    lv_obj_t *v2 = lv_obj_create(parent);
    lv_obj_set_pos(v2, PAD_MX + 258, 1706);
    lv_obj_set_size(v2, 1, 56);
    lv_obj_set_style_bg_color(v2, UI_COLOR_RULE_DIM, 0);
    lv_obj_set_style_bg_opa(v2, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(v2, 0, 0);

    lv_obj_t *fp_k = ui_create_label(parent, "PACKAGE", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(fp_k, PAD_MX + 274, 1702);
    s_ui.foot_pwr = ui_create_label(parent, "---", &lv_font_montserrat_28, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_ui.foot_pwr, PAD_MX + 274, 1728);
    s_ui.foot_w_unit = ui_create_label(parent, "W", &lv_font_montserrat_14, UI_COLOR_RED, 0);
    lv_obj_set_pos(s_ui.foot_w_unit, PAD_MX + 344, 1742);

    sync_pomo_ui();
}

void mode_pad_tick(float dt_sec)
{
    if (s_pomo_state != POMO_RUNNING || dt_sec <= 0.0f) return;
    s_pomo_rem_sec -= dt_sec;
    if (s_pomo_rem_sec <= 0.0f) {
        s_pomo_rem_sec = 0.0f;
        s_pomo_state = POMO_DONE;
    }
}

bool mode_pad_pomodoro_alarming(void)
{
    return s_pomo_state == POMO_DONE;
}

void mode_pad_update(const pad_status_t *pad, const telemetry_snapshot_t *tel)
{
    if (pad == NULL || tel == NULL || s_ui.pomo_time_lbl == NULL) return;

    const lv_color_t accent = ui_accent_color(tel->accent_rgb);
    const bool cfg_changed = (tel->config_version != s_ui.last_cfg_ver);
    if (cfg_changed) {
        s_ui.last_cfg_ver = tel->config_version;
        s_cur_accent = accent;
        s_ui.ring_st.accent = accent;
        ui_set_text_color_if_changed(s_ui.idx_lbls[0], accent);
        ui_set_text_color_if_changed(s_ui.idx_lbls[1], accent);
        ui_set_text_color_if_changed(s_ui.foot_w_unit, accent);
        lv_obj_set_style_bg_color(s_ui.pomo_start_btn, accent, 0);
        lv_obj_invalidate(s_ui.pomo_ring_obj);
    }

    sync_pomo_ui();

    if (pad->version != s_ui.last_pad_ver || cfg_changed) {
        s_ui.last_pad_ver = pad->version;
        for (uint8_t i = 0; i < PAD_KEY_CNT; i++) {
            ui_label_set_text_if_changed(s_ui.key_title_lbls[i], pad->slots[i].title);
            if (pad->slots[i].custom || (i != 0 && i != 1 && i != 6 && i != 7)) {
                ui_label_set_text_if_changed(s_ui.key_sub_lbls[i], pad->slots[i].sub);
            }
            if (pad->slots[i].custom) {
                style_key_inverted(i, false, UI_COLOR_BG, accent, UI_COLOR_WHITE);
            } else if (i != 0 && i != 1 && i != 6) {
                style_key_inverted(i, false, UI_COLOR_BG, UI_COLOR_TRACK, UI_COLOR_SILVER);
            }
        }

        if (!pad->slots[0].custom) {
            ui_label_set_text_if_changed(s_ui.key_sub_lbls[0], pad->audio_out);
            style_key_inverted(0, false, UI_COLOR_BG, accent, UI_COLOR_WHITE);
        }
        // Key 02: MIC MUTE — Teenage Engineering 标志性实心徕卡红反色块！
        if (!pad->slots[1].custom) {
            ui_label_set_text_if_changed(s_ui.key_sub_lbls[1], !pad->mic_known ? "--" : pad->mic_muted ? "MUTED" : "LIVE");
            style_key_inverted(1, pad->mic_muted, UI_COLOR_RED, UI_COLOR_TRACK, UI_COLOR_SILVER);
        }
        // Key 07: POWER PLAN — 激活高性能时实心强调色反色块！
        if (!pad->slots[6].custom) {
            ui_label_set_text_if_changed(s_ui.key_sub_lbls[6], pad->high_perf ? "HIGH PERF" : "BALANCED");
            style_key_inverted(6, pad->high_perf, accent, UI_COLOR_TRACK, UI_COLOR_SILVER);
        }
        if (!pad->slots[7].custom) {
            ui_label_set_text_if_changed(s_ui.key_sub_lbls[7], ui_theme_is_light() ? "WHITE THEME" : "PURE BLACK");
        }
    }

    if (s_ui.toast_until_us > 0 && esp_timer_get_time() >= s_ui.toast_until_us) {
        s_ui.toast_until_us = 0;
        ui_label_set_text_if_changed(s_ui.toast_lbl, "2x5 DECK");
        ui_set_text_color_if_changed(s_ui.toast_lbl, UI_COLOR_DIM);
    }

    char cbuf[12], gbuf[12], pbuf[12];
    TEL_FORMAT(cbuf, &tel->smooth, TEL_CPU_TEMP, "%dC", (int)lroundf(tel->smooth.cpu_temp));
    TEL_FORMAT(gbuf, &tel->smooth, TEL_GPU_TEMP, "%dC", (int)lroundf(tel->smooth.gpu_temp));
    TEL_FORMAT(pbuf, &tel->smooth, TEL_POWER, "%d", (int)lroundf(tel->smooth.cpu_power_w + tel->smooth.gpu_power_w));
    ui_label_set_text_if_changed(s_ui.foot_cpu, cbuf);
    ui_label_set_text_if_changed(s_ui.foot_gpu, gbuf);
    ui_label_set_text_if_changed(s_ui.foot_pwr, pbuf);
    ui_set_text_color_if_changed(s_ui.foot_cpu, (tel->smooth.cpu_temp >= (float)tel->cpu_alert_c) ? UI_COLOR_RED : UI_COLOR_WHITE);
    ui_set_text_color_if_changed(s_ui.foot_gpu, (tel->smooth.gpu_temp >= (float)tel->gpu_alert_c) ? UI_COLOR_RED : UI_COLOR_WHITE);
}
