// -*- coding: utf-8 -*-
// 表盘 02「BRAUN / 博朗 · TE 游标仪器」
// 物理毫米刻度尺 + 实时滑动徕卡红三角游标 + 单色示波带 + 32段矩阵内存条

#include "face_braun.h"
#include "ui_theme.h"

#include <math.h>
#include <stdio.h>

#define BRAUN_MX      28
#define BRAUN_INNER_W (UI_SCREEN_W - BRAUN_MX * 2) // 384px

typedef struct {
    float frac;          // 0.0 .. 1.0
    float hot_from_frac; // >= 此比例的刻度绘为红警色（>1.0 表示无红区）
    lv_color_t accent;   // 游标与指示针主题信号色
    int32_t last_px;
} braun_ruler_state_t;

typedef struct {
    float ram_frac;
    float vram_frac;
    lv_color_t accent;
    int8_t last_ram_seg;
    int8_t last_vram_seg;
} braun_mem_state_t;

typedef struct {
    // 01 FPS / PWR
    lv_obj_t *hero_title;
    lv_obj_t *hero_pill;
    lv_obj_t *hero_pill_lbl;
    lv_obj_t *hero_val;
    lv_obj_t *hero_unit;
    lv_obj_t *hero_side;
    lv_obj_t *hero_ruler;
    lv_obj_t *hero_scale_lbls[5];
    braun_ruler_state_t hero_rs;

    // 02 CPU
    lv_obj_t *cpu_title;
    lv_obj_t *cpu_pill_lbl;
    lv_obj_t *cpu_val;
    lv_obj_t *cpu_deg;
    lv_obj_t *cpu_side;
    lv_obj_t *cpu_ruler;
    braun_ruler_state_t cpu_rs;
    lv_obj_t *cpu_chart;
    lv_chart_series_t *cpu_ser;

    // 03 GPU
    lv_obj_t *gpu_title;
    lv_obj_t *gpu_pill_lbl;
    lv_obj_t *gpu_val;
    lv_obj_t *gpu_deg;
    lv_obj_t *gpu_side;
    lv_obj_t *gpu_ruler;
    braun_ruler_state_t gpu_rs;
    lv_obj_t *gpu_chart;
    lv_chart_series_t *gpu_ser;

    // 04 Memory
    lv_obj_t *mem_hdr_val;
    lv_obj_t *mem_bar_obj;
    braun_mem_state_t mem_st;
    lv_obj_t *mem_ram_sub;
    lv_obj_t *mem_vram_sub;
    lv_obj_t *total_pwr_lbl;

    uint32_t last_hist_ver;
    uint32_t last_cfg_ver;
} braun_ui_t;

static braun_ui_t s_ui = {0};

static void on_ruler_draw_post(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    braun_ruler_state_t *st = (braun_ruler_state_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    const int32_t x0 = coords.x1;
    const int32_t y0 = coords.y1;
    const int32_t w = lv_area_get_width(&coords);
    const int32_t h = lv_area_get_height(&coords);

    // 1. 绘制 41 根物理毫米刻度线（0..40）
    const int ticks = 40;
    lv_draw_line_dsc_t ld;
    lv_draw_line_dsc_init(&ld);
    ld.opa = LV_OPA_COVER;

    for (int i = 0; i <= ticks; i++) {
        const float f = (float)i / (float)ticks;
        const int32_t tx = x0 + 2 + (int32_t)lroundf(f * (float)(w - 4));
        const bool is_major = (i % 10 == 0);
        const bool is_mid   = (i % 5 == 0);
        const int32_t th    = is_major ? 28 : (is_mid ? 19 : 11);
        const bool is_hot   = (f >= st->hot_from_frac);

        ld.p1.x = tx;
        ld.p1.y = y0 + h - th;
        ld.p2.x = tx;
        ld.p2.y = y0 + h;
        ld.width = is_major ? 2 : 1;
        ld.color = is_hot ? UI_COLOR_RED
                 : is_major ? UI_COLOR_WHITE
                 : is_mid ? UI_COLOR_MUTED
                 : UI_COLOR_RULE;
        lv_draw_line(layer, &ld);
    }

    // 2. 绘制顶部滑动倒三角游标 + 垂直指示针（超红警区时切告警红，否则随主题信号色）
    float frac = st->frac;
    if (frac < 0.0f) frac = 0.0f;
    if (frac > 1.0f) frac = 1.0f;
    const int32_t cx = x0 + 2 + (int32_t)lroundf(frac * (float)(w - 4));
    const lv_color_t ptr_col = (frac >= st->hot_from_frac) ? UI_COLOR_RED : st->accent;

    lv_draw_triangle_dsc_t td;
    lv_draw_triangle_dsc_init(&td);
    td.color = ptr_col;
    td.opa = LV_OPA_COVER;
    td.p[0].x = cx - 7; td.p[0].y = y0;
    td.p[1].x = cx + 7; td.p[1].y = y0;
    td.p[2].x = cx;     td.p[2].y = y0 + 12;
    lv_draw_triangle(layer, &td);

    ld.p1.x = cx;
    ld.p1.y = y0 + 12;
    ld.p2.x = cx;
    ld.p2.y = y0 + h;
    ld.width = 2;
    ld.color = ptr_col;
    lv_draw_line(layer, &ld);
}

static void on_mem_draw_post(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    braun_mem_state_t *st = (braun_mem_state_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    const int32_t x0 = coords.x1;
    const int32_t y0 = coords.y1;

    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = 0;
    rd.bg_opa = LV_OPA_COVER;

    const int segs = 32;
    const int ram_on  = (int)lroundf(st->ram_frac * (float)segs);
    const int vram_on = (int)lroundf(st->vram_frac * (float)segs);

    for (int i = 0; i < segs; i++) {
        // Row 1: RAM
        lv_area_t a1 = { x0 + i * 12, y0 + 4, x0 + i * 12 + 7, y0 + 28 };
        rd.bg_color = (i < ram_on)
                    ? (i >= 27 ? st->accent : UI_COLOR_WHITE)
                    : UI_COLOR_TRACK;
        lv_draw_rect(layer, &rd, &a1);

        // Row 2: VRAM
        lv_area_t a2 = { x0 + i * 12, y0 + 42, x0 + i * 12 + 7, y0 + 66 };
        rd.bg_color = (i < vram_on)
                    ? (i >= 25 ? st->accent : UI_COLOR_WHITE)
                    : UI_COLOR_TRACK;
        lv_draw_rect(layer, &rd, &a2);
    }
}

static lv_obj_t *create_outline_pill(lv_obj_t *parent, int32_t y, const char *txt,
                                     lv_color_t border_col, lv_color_t text_col,
                                     lv_obj_t **out_lbl)
{
    lv_obj_t *box = lv_obj_create(parent);
    lv_obj_set_size(box, LV_SIZE_CONTENT, 28);
    lv_obj_align(box, LV_ALIGN_TOP_RIGHT, -BRAUN_MX, y);
    lv_obj_set_style_bg_opa(box, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_color(box, border_col, 0);
    lv_obj_set_style_border_width(box, 1, 0);
    lv_obj_set_style_radius(box, 0, 0);
    lv_obj_set_style_pad_hor(box, 10, 0);
    lv_obj_set_style_pad_ver(box, 3, 0);
    lv_obj_clear_flag(box, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    *out_lbl = ui_create_label(box, txt, &lv_font_montserrat_14, text_col, 2);
    lv_obj_center(*out_lbl);
    return box;
}

static lv_obj_t *create_ruler_canvas(lv_obj_t *parent, int32_t y, braun_ruler_state_t *st, float hot_from)
{
    st->frac = 0.0f;
    st->hot_from_frac = hot_from;
    st->accent = UI_COLOR_RED;
    st->last_px = -1;

    lv_obj_t *obj = lv_obj_create(parent);
    lv_obj_set_pos(obj, BRAUN_MX, y);
    lv_obj_set_size(obj, BRAUN_INNER_W, 54);
    lv_obj_set_style_bg_opa(obj, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(obj, 0, 0);
    lv_obj_set_style_radius(obj, 0, 0);
    lv_obj_set_style_pad_all(obj, 0, 0);
    lv_obj_clear_flag(obj, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(obj, on_ruler_draw_post, LV_EVENT_DRAW_POST, st);
    return obj;
}

static void create_scale_row(lv_obj_t *parent, int32_t y, const char *labels[5],
                             bool last_red, lv_obj_t *out_lbls[5])
{
    for (int i = 0; i < 5; i++) {
        lv_color_t col = (last_red && i == 4) ? UI_COLOR_RED : UI_COLOR_DIM;
        lv_obj_t *l = ui_create_label(parent, labels[i], &lv_font_montserrat_14, col, 1);
        if (i == 0) {
            lv_obj_set_pos(l, BRAUN_MX, y);
        } else if (i == 4) {
            lv_obj_align(l, LV_ALIGN_TOP_RIGHT, -BRAUN_MX, y);
        } else {
            const int32_t cx = BRAUN_MX + (BRAUN_INNER_W * i) / 4;
            lv_obj_align(l, LV_ALIGN_TOP_LEFT, cx - 14, y);
        }
        if (out_lbls != NULL) {
            out_lbls[i] = l;
        }
    }
}

static void update_ruler(lv_obj_t *obj, braun_ruler_state_t *st, float frac)
{
    if (frac < 0.0f) frac = 0.0f;
    if (frac > 1.0f) frac = 1.0f;
    st->frac = frac;
    const int32_t px = (int32_t)lroundf(frac * (float)(BRAUN_INNER_W - 4));
    if (px != st->last_px) {
        st->last_px = px;
        lv_obj_invalidate(obj);
    }
}

void face_braun_create(lv_obj_t *parent)
{
    lv_obj_set_style_bg_color(parent, UI_COLOR_BG_BRAUN, 0);
    lv_obj_set_style_bg_opa(parent, LV_OPA_COVER, 0);
    lv_obj_set_style_pad_all(parent, 0, 0);
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLLABLE);

    // ======================== 01 FRAME RATE / POWER (y: 26 .. 310) ========================
    s_ui.hero_title = ui_create_label(parent, "01  FRAME RATE", &lv_font_montserrat_16, UI_COLOR_WHITE, 3);
    lv_obj_set_pos(s_ui.hero_title, BRAUN_MX, 28);
    s_ui.hero_pill = create_outline_pill(parent, 24, "ETW", UI_COLOR_RED, UI_COLOR_RED, &s_ui.hero_pill_lbl);

    s_ui.hero_val = ui_create_label(parent, "148", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.hero_val, -2, 0);
    lv_obj_set_pos(s_ui.hero_val, BRAUN_MX - 2, 76);

    s_ui.hero_unit = ui_create_label(parent, "FPS", &lv_font_montserrat_20, UI_COLOR_MUTED, 2);
    lv_obj_align_to(s_ui.hero_unit, s_ui.hero_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 10, -10);

    s_ui.hero_side = ui_create_label(parent, "1% LOW\n118 FPS", &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_set_style_text_align(s_ui.hero_side, LV_TEXT_ALIGN_RIGHT, 0);
    lv_obj_set_style_text_line_space(s_ui.hero_side, 8, 0);
    lv_obj_align(s_ui.hero_side, LV_ALIGN_TOP_RIGHT, -BRAUN_MX, 92);

    s_ui.hero_ruler = create_ruler_canvas(parent, 198, &s_ui.hero_rs, 1.1f);
    const char *fps_ticks[5] = { "0", "60", "120", "180", "240" };
    create_scale_row(parent, 260, fps_ticks, false, s_ui.hero_scale_lbls);

    ui_create_hairline(parent, BRAUN_MX, 304, BRAUN_INNER_W, UI_COLOR_RULE);

    // ======================== 02 CPU (y: 332 .. 832) ========================
    s_ui.cpu_title = ui_create_label(parent, "02  CPU / 9850X3D", &lv_font_montserrat_16, UI_COLOR_WHITE, 2);
    lv_obj_set_pos(s_ui.cpu_title, BRAUN_MX, 334);
    create_outline_pill(parent, 330, "5.18 GHz / 64W", UI_COLOR_RULE, UI_COLOR_SILVER, &s_ui.cpu_pill_lbl);

    s_ui.cpu_val = ui_create_label(parent, "58", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.cpu_val, -2, 0);
    lv_obj_set_pos(s_ui.cpu_val, BRAUN_MX - 2, 384);

    s_ui.cpu_deg = ui_create_label(parent, "°C", &lv_font_montserrat_24, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.cpu_deg, s_ui.cpu_val, LV_ALIGN_OUT_RIGHT_TOP, 6, 8);

    s_ui.cpu_side = ui_create_label(parent, "LOAD  44%\nTCTL  OK", &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_set_style_text_align(s_ui.cpu_side, LV_TEXT_ALIGN_RIGHT, 0);
    lv_obj_set_style_text_line_space(s_ui.cpu_side, 8, 0);
    lv_obj_align(s_ui.cpu_side, LV_ALIGN_TOP_RIGHT, -BRAUN_MX, 400);

    s_ui.cpu_ruler = create_ruler_canvas(parent, 504, &s_ui.cpu_rs, 0.775f);
    const char *temp_ticks[5] = { "20°", "40°", "60°", "80°", "100°" };
    create_scale_row(parent, 566, temp_ticks, true, NULL);

    ui_create_hairline(parent, BRAUN_MX, 608, BRAUN_INNER_W, UI_COLOR_RULE_DIM);
    s_ui.cpu_chart = ui_create_mono_scope(parent, BRAUN_MX, 616, BRAUN_INNER_W, 174,
                                          UI_COLOR_WHITE, &s_ui.cpu_ser);
    ui_create_hairline(parent, BRAUN_MX, 796, BRAUN_INNER_W, UI_COLOR_RULE_DIM);

    ui_create_hairline(parent, BRAUN_MX, 826, BRAUN_INNER_W, UI_COLOR_RULE);

    // ======================== 03 GPU (y: 854 .. 1354) ========================
    s_ui.gpu_title = ui_create_label(parent, "03  GPU / RX 7800 XT", &lv_font_montserrat_16, UI_COLOR_WHITE, 2);
    lv_obj_set_pos(s_ui.gpu_title, BRAUN_MX, 856);
    create_outline_pill(parent, 852, "2610 MHz / 215W", UI_COLOR_RULE, UI_COLOR_SILVER, &s_ui.gpu_pill_lbl);

    s_ui.gpu_val = ui_create_label(parent, "66", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.gpu_val, -2, 0);
    lv_obj_set_pos(s_ui.gpu_val, BRAUN_MX - 2, 906);

    s_ui.gpu_deg = ui_create_label(parent, "°C", &lv_font_montserrat_24, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.gpu_deg, s_ui.gpu_val, LV_ALIGN_OUT_RIGHT_TOP, 6, 8);

    s_ui.gpu_side = ui_create_label(parent, "LOAD  80%\nEDGE  OK", &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_set_style_text_align(s_ui.gpu_side, LV_TEXT_ALIGN_RIGHT, 0);
    lv_obj_set_style_text_line_space(s_ui.gpu_side, 8, 0);
    lv_obj_align(s_ui.gpu_side, LV_ALIGN_TOP_RIGHT, -BRAUN_MX, 922);

    s_ui.gpu_ruler = create_ruler_canvas(parent, 1026, &s_ui.gpu_rs, 0.775f);
    create_scale_row(parent, 1088, temp_ticks, true, NULL);

    ui_create_hairline(parent, BRAUN_MX, 1130, BRAUN_INNER_W, UI_COLOR_RULE_DIM);
    s_ui.gpu_chart = ui_create_mono_scope(parent, BRAUN_MX, 1138, BRAUN_INNER_W, 174,
                                          UI_COLOR_RED, &s_ui.gpu_ser);
    ui_create_hairline(parent, BRAUN_MX, 1318, BRAUN_INNER_W, UI_COLOR_RULE_DIM);

    ui_create_hairline(parent, BRAUN_MX, 1348, BRAUN_INNER_W, UI_COLOR_RULE);

    // ======================== 04 MEMORY & DRAW (y: 1378 .. 1730) ========================
    lv_obj_t *m_t = ui_create_label(parent, "04  MEMORY", &lv_font_montserrat_16, UI_COLOR_WHITE, 3);
    lv_obj_set_pos(m_t, BRAUN_MX, 1380);
    s_ui.mem_hdr_val = ui_create_label(parent, "RAM 16.4G / VRAM 10.6G", &lv_font_montserrat_14, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.mem_hdr_val, LV_ALIGN_TOP_RIGHT, -BRAUN_MX, 1382);

    s_ui.mem_st.accent = UI_COLOR_RED;
    s_ui.mem_st.last_ram_seg = -1;
    s_ui.mem_st.last_vram_seg = -1;
    s_ui.mem_bar_obj = lv_obj_create(parent);
    lv_obj_set_pos(s_ui.mem_bar_obj, BRAUN_MX, 1424);
    lv_obj_set_size(s_ui.mem_bar_obj, BRAUN_INNER_W, 74);
    lv_obj_set_style_bg_opa(s_ui.mem_bar_obj, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(s_ui.mem_bar_obj, 0, 0);
    lv_obj_set_style_radius(s_ui.mem_bar_obj, 0, 0);
    lv_obj_set_style_pad_all(s_ui.mem_bar_obj, 0, 0);
    lv_obj_clear_flag(s_ui.mem_bar_obj, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(s_ui.mem_bar_obj, on_mem_draw_post, LV_EVENT_DRAW_POST, &s_ui.mem_st);

    s_ui.mem_ram_sub = ui_create_label(parent, "RAM  51%   16.4 / 32 GB", &lv_font_montserrat_14, UI_COLOR_MUTED, 1);
    lv_obj_set_pos(s_ui.mem_ram_sub, BRAUN_MX, 1514);
    s_ui.mem_vram_sub = ui_create_label(parent, "VRAM  66%  10.6 / 16 GB", &lv_font_montserrat_14, UI_COLOR_MUTED, 1);
    lv_obj_set_pos(s_ui.mem_vram_sub, BRAUN_MX, 1544);

    ui_create_hairline(parent, BRAUN_MX, 1592, BRAUN_INNER_W, UI_COLOR_RULE);

    lv_obj_t *pwr_k = ui_create_label(parent, "TOTAL POWER", &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(pwr_k, BRAUN_MX, 1630);
    lv_obj_t *pwr_s = ui_create_label(parent, "CS-440 MK.II", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(pwr_s, BRAUN_MX, 1658);

    s_ui.total_pwr_lbl = ui_create_label(parent, "279W", &font_monolith_44, UI_COLOR_WHITE, 0);
    lv_obj_align(s_ui.total_pwr_lbl, LV_ALIGN_TOP_RIGHT, -BRAUN_MX, 1624);

    s_ui.last_hist_ver = UINT32_MAX;
    s_ui.last_cfg_ver = UINT32_MAX;
}

void face_braun_update(const telemetry_snapshot_t *snap)
{
    const telemetry_metrics_t *m = &snap->smooth;
    const lv_color_t accent = ui_accent_color(snap->accent_rgb);
    char buf[64];

    if (snap->config_version != s_ui.last_cfg_ver) {
        s_ui.last_cfg_ver = snap->config_version;
        snprintf(buf, sizeof(buf), "02  CPU / %s", snap->cpu_short);
        ui_label_set_text_if_changed(s_ui.cpu_title, buf);
        snprintf(buf, sizeof(buf), "03  GPU / %s", snap->gpu_short);
        ui_label_set_text_if_changed(s_ui.gpu_title, buf);

        s_ui.hero_rs.accent = accent;
        s_ui.cpu_rs.accent = accent;
        s_ui.gpu_rs.accent = accent;
        s_ui.cpu_rs.hot_from_frac = ((float)snap->cpu_alert_c - 20.0f) / 80.0f;
        s_ui.gpu_rs.hot_from_frac = ((float)snap->gpu_alert_c - 20.0f) / 80.0f;
        s_ui.mem_st.accent = accent;

        lv_chart_set_series_color(s_ui.gpu_chart, s_ui.gpu_ser, accent);
        lv_obj_invalidate(s_ui.hero_ruler);
        lv_obj_invalidate(s_ui.cpu_ruler);
        lv_obj_invalidate(s_ui.gpu_ruler);
        lv_obj_invalidate(s_ui.mem_bar_obj);
    }

    // 1. FPS / Power
    if (m->fps > 1.0f) {
        ui_label_set_text_if_changed(s_ui.hero_title, "01  FRAME RATE");
        ui_label_set_text_if_changed(s_ui.hero_pill_lbl, "ETW");
        if (!lv_color_eq(lv_obj_get_style_border_color(s_ui.hero_pill, 0), accent)) {
            lv_obj_set_style_border_color(s_ui.hero_pill, accent, 0);
        }
        ui_set_text_color_if_changed(s_ui.hero_pill_lbl, accent);

        TEL_FORMAT(buf, m, TEL_FPS, "%d", (int)lroundf(m->fps));
        const bool v_chg = ui_label_set_text_if_changed(s_ui.hero_val, buf);
        const bool u_chg = ui_label_set_text_if_changed(s_ui.hero_unit, "FPS");
        if (v_chg || u_chg) {
            lv_obj_update_layout(s_ui.hero_val);
            lv_obj_align_to(s_ui.hero_unit, s_ui.hero_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 10, -10);
        }

        if (m->fps_1p_low > 1.0f) {
            TEL_FORMAT(buf, m, TEL_FPS_1P_LOW, "1%% LOW\n%d FPS", (int)lroundf(m->fps_1p_low));
        } else {
            snprintf(buf, sizeof(buf), "1%% LOW\n-- FPS");
        }
        ui_label_set_text_if_changed(s_ui.hero_side, buf);
        ui_label_set_text_if_changed(s_ui.hero_scale_lbls[1], "60");
        ui_label_set_text_if_changed(s_ui.hero_scale_lbls[2], "120");
        ui_label_set_text_if_changed(s_ui.hero_scale_lbls[3], "180");
        ui_label_set_text_if_changed(s_ui.hero_scale_lbls[4], "240");
        update_ruler(s_ui.hero_ruler, &s_ui.hero_rs, m->fps / 240.0f);
    } else {
        const float total_w = telemetry_has(m, TEL_POWER) ? m->cpu_power_w + m->gpu_power_w : 0.0f;
        ui_label_set_text_if_changed(s_ui.hero_title, "01  SYS POWER");
        ui_label_set_text_if_changed(s_ui.hero_pill_lbl, "IDLE");
        if (!lv_color_eq(lv_obj_get_style_border_color(s_ui.hero_pill, 0), UI_COLOR_RULE)) {
            lv_obj_set_style_border_color(s_ui.hero_pill, UI_COLOR_RULE, 0);
        }
        ui_set_text_color_if_changed(s_ui.hero_pill_lbl, UI_COLOR_SILVER);

        TEL_FORMAT(buf, m, TEL_POWER, "%d", (int)lroundf(total_w));
        const bool v_chg = ui_label_set_text_if_changed(s_ui.hero_val, buf);
        const bool u_chg = ui_label_set_text_if_changed(s_ui.hero_unit, "W");
        if (v_chg || u_chg) {
            lv_obj_update_layout(s_ui.hero_val);
            lv_obj_align_to(s_ui.hero_unit, s_ui.hero_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 10, -10);
        }

        TEL_FORMAT(buf, m, TEL_POWER, "CPU %dW\nGPU %dW",
                 (int)lroundf(m->cpu_power_w), (int)lroundf(m->gpu_power_w));
        ui_label_set_text_if_changed(s_ui.hero_side, buf);
        ui_label_set_text_if_changed(s_ui.hero_scale_lbls[1], "100");
        ui_label_set_text_if_changed(s_ui.hero_scale_lbls[2], "200");
        ui_label_set_text_if_changed(s_ui.hero_scale_lbls[3], "300");
        ui_label_set_text_if_changed(s_ui.hero_scale_lbls[4], "400W");
        update_ruler(s_ui.hero_ruler, &s_ui.hero_rs, total_w / 400.0f);
    }

    // 2. CPU
    TEL_FORMAT(buf, m, TEL_CPU_CLOCK_MHZ | TEL_CPU_POWER_W, "%.2f GHz / %dW", m->cpu_clock_mhz / 1000.0f, (int)lroundf(m->cpu_power_w));
    ui_label_set_text_if_changed(s_ui.cpu_pill_lbl, buf);

    TEL_FORMAT(buf, m, TEL_CPU_TEMP, "%d", (int)lroundf(m->cpu_temp));
    if (ui_label_set_text_if_changed(s_ui.cpu_val, buf)) {
        lv_obj_update_layout(s_ui.cpu_val);
        lv_obj_align_to(s_ui.cpu_deg, s_ui.cpu_val, LV_ALIGN_OUT_RIGHT_TOP, 6, 8);
    }
    ui_set_text_color_if_changed(s_ui.cpu_val, ui_temp_color_thresh(m->cpu_temp, snap->cpu_alert_c));

    TEL_FORMAT(buf, m, TEL_CPU_USAGE | TEL_CPU_TEMP, "LOAD  %d%%\nTCTL  %s",
             (int)lroundf(m->cpu_usage), (m->cpu_temp >= (float)snap->cpu_alert_c) ? "HOT" : "OK");
    ui_label_set_text_if_changed(s_ui.cpu_side, buf);
    update_ruler(s_ui.cpu_ruler, &s_ui.cpu_rs, (m->cpu_temp - 20.0f) / 80.0f);

    // 3. GPU
    TEL_FORMAT(buf, m, TEL_GPU_CLOCK_MHZ | TEL_GPU_POWER_W, "%d MHz / %dW", (int)lroundf(m->gpu_clock_mhz), (int)lroundf(m->gpu_power_w));
    ui_label_set_text_if_changed(s_ui.gpu_pill_lbl, buf);

    TEL_FORMAT(buf, m, TEL_GPU_TEMP, "%d", (int)lroundf(m->gpu_temp));
    if (ui_label_set_text_if_changed(s_ui.gpu_val, buf)) {
        lv_obj_update_layout(s_ui.gpu_val);
        lv_obj_align_to(s_ui.gpu_deg, s_ui.gpu_val, LV_ALIGN_OUT_RIGHT_TOP, 6, 8);
    }
    ui_set_text_color_if_changed(s_ui.gpu_val, ui_temp_color_thresh(m->gpu_temp, snap->gpu_alert_c));

    TEL_FORMAT(buf, m, TEL_GPU_USAGE | TEL_GPU_TEMP, "LOAD  %d%%\nEDGE  %s",
             (int)lroundf(m->gpu_usage), (m->gpu_temp >= (float)snap->gpu_alert_c) ? "HOT" : "OK");
    ui_label_set_text_if_changed(s_ui.gpu_side, buf);
    update_ruler(s_ui.gpu_ruler, &s_ui.gpu_rs, (m->gpu_temp - 20.0f) / 80.0f);

    // 4. Memory
    const float ram_f = (m->ram_total_gb > 0.1f) ? (m->ram_used_gb / m->ram_total_gb) : 0.0f;
    const float vram_f = (m->vram_total_gb > 0.1f) ? (m->vram_used_gb / m->vram_total_gb) : 0.0f;
    s_ui.mem_st.ram_frac = ram_f < 0.0f ? 0.0f : (ram_f > 1.0f ? 1.0f : ram_f);
    s_ui.mem_st.vram_frac = vram_f < 0.0f ? 0.0f : (vram_f > 1.0f ? 1.0f : vram_f);

    const int8_t r_seg = (int8_t)lroundf(s_ui.mem_st.ram_frac * 32.0f);
    const int8_t v_seg = (int8_t)lroundf(s_ui.mem_st.vram_frac * 32.0f);
    if (r_seg != s_ui.mem_st.last_ram_seg || v_seg != s_ui.mem_st.last_vram_seg) {
        s_ui.mem_st.last_ram_seg = r_seg;
        s_ui.mem_st.last_vram_seg = v_seg;
        lv_obj_invalidate(s_ui.mem_bar_obj);
    }

    TEL_FORMAT(buf, m, TEL_RAM_USED_GB | TEL_VRAM_USED_GB, "RAM %.1fG / VRAM %.1fG", m->ram_used_gb, m->vram_used_gb);
    ui_label_set_text_if_changed(s_ui.mem_hdr_val, buf);
    TEL_FORMAT(buf, m, TEL_RAM, "RAM  %d%%   %.1f / %.0f GB",
             (int)lroundf(s_ui.mem_st.ram_frac * 100.0f), m->ram_used_gb, m->ram_total_gb);
    ui_label_set_text_if_changed(s_ui.mem_ram_sub, buf);
    TEL_FORMAT(buf, m, TEL_VRAM, "VRAM  %d%%  %.1f / %.0f GB",
             (int)lroundf(s_ui.mem_st.vram_frac * 100.0f), m->vram_used_gb, m->vram_total_gb);
    ui_label_set_text_if_changed(s_ui.mem_vram_sub, buf);

    TEL_FORMAT(buf, m, TEL_POWER, "%dW", (int)lroundf(m->cpu_power_w + m->gpu_power_w));
    ui_label_set_text_if_changed(s_ui.total_pwr_lbl, buf);

    // 5. History scopes
    if (snap->hist_version != s_ui.last_hist_ver) {
        s_ui.last_hist_ver = snap->hist_version;
        for (int i = 0; i < TELEMETRY_HISTORY_LEN; i++) {
            lv_chart_set_value_by_id(s_ui.cpu_chart, s_ui.cpu_ser, i, snap->hist_cpu_usage[i] < 0 ? LV_CHART_POINT_NONE : snap->hist_cpu_usage[i]);
            lv_chart_set_value_by_id(s_ui.gpu_chart, s_ui.gpu_ser, i, snap->hist_gpu_usage[i] < 0 ? LV_CHART_POINT_NONE : snap->hist_gpu_usage[i]);
        }
        lv_chart_refresh(s_ui.cpu_chart);
        lv_chart_refresh(s_ui.gpu_chart);
    }
}
