// -*- coding: utf-8 -*-
// 表盘 04「AVIONICS / 航电纵贯光轴 HUD」
// 专为 440x1920 1:4.36 细长竖屏定制：左侧 84px 全高标尺光轴 + 动态徕卡红负荷区 + 水平引出线 + 右侧悬浮读数

#include "face_avionics.h"
#include "ui_theme.h"

#include <math.h>
#include <stdio.h>

#define HUD_SPINE_W   84
#define HUD_RIGHT_X   112
#define HUD_RIGHT_W   (UI_SCREEN_W - HUD_RIGHT_X - 26) // 302px

typedef struct {
    int32_t red_y1;
    int32_t red_y2;
    bool node_hot[4];
    lv_color_t accent;
} hud_spine_state_t;

typedef struct {
    lv_obj_t *spine_obj;
    hud_spine_state_t spine_st;
    lv_obj_t *node_idx_lbls[4];

    // 01 FPS / Power
    lv_obj_t *n1_tag;
    lv_obj_t *n1_val;
    lv_obj_t *n1_unit;
    lv_obj_t *n1_meta;
    lv_obj_t *n1_bar;

    // 02 CPU
    lv_obj_t *n2_tag;
    lv_obj_t *n2_val;
    lv_obj_t *n2_deg;
    lv_obj_t *n2_meta;
    lv_obj_t *n2_bar;
    lv_obj_t *n2_chart;
    lv_chart_series_t *n2_ser;

    // 03 GPU
    lv_obj_t *n3_tag;
    lv_obj_t *n3_val;
    lv_obj_t *n3_deg;
    lv_obj_t *n3_meta;
    lv_obj_t *n3_bar;
    lv_obj_t *n3_chart;
    lv_chart_series_t *n3_ser;

    // 04 Memory & Power
    lv_obj_t *n4_ram_lbl;
    lv_obj_t *n4_ram_bar;
    lv_obj_t *n4_vram_lbl;
    lv_obj_t *n4_vram_bar;
    lv_obj_t *n4_pwr_lbl;

    uint32_t last_hist_ver;
    uint32_t last_cfg_ver;
} avionics_ui_t;

static avionics_ui_t s_ui = {0};

static const int32_t s_node_y[4] = { 92, 466, 978, 1480 };

static void on_spine_draw_post(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    hud_spine_state_t *st = (hud_spine_state_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    const int32_t x0 = coords.x1;
    const int32_t y0 = coords.y1;
    const int32_t h  = lv_area_get_height(&coords);

    // 1. 全高纵贯标尺刻度线（每 16px 一根，每 80px 主刻度）
    lv_draw_line_dsc_t ld;
    lv_draw_line_dsc_init(&ld);
    ld.opa = LV_OPA_COVER;

    for (int32_t y = 24; y < h - 24; y += 16) {
        const bool major = ((y - 24) % 80 == 0);
        const bool mid   = ((y - 24) % 40 == 0);
        const int32_t len = major ? 28 : (mid ? 16 : 8);

        ld.p1.x = x0 + HUD_SPINE_W - len;
        ld.p1.y = y0 + y;
        ld.p2.x = x0 + HUD_SPINE_W;
        ld.p2.y = y0 + y;
        ld.width = major ? 2 : 1;
        ld.color = major ? UI_COLOR_MUTED : UI_COLOR_RULE;
        lv_draw_line(layer, &ld);
    }

    // 2. 动态主题色光轴活动区（右侧 4px 宽实心条）
    if (st->red_y2 > st->red_y1) {
        lv_draw_rect_dsc_t rd;
        lv_draw_rect_dsc_init(&rd);
        rd.bg_color = st->accent;
        rd.bg_opa = LV_OPA_COVER;
        rd.radius = 0;
        lv_area_t a = {
            x0 + HUD_SPINE_W - 4,
            y0 + st->red_y1,
            x0 + HUD_SPINE_W - 1,
            y0 + st->red_y2,
        };
        lv_draw_rect(layer, &rd, &a);
    }

    // 3. 四个节点的水平引出线与锚点圆
    lv_draw_rect_dsc_t dot;
    lv_draw_rect_dsc_init(&dot);
    dot.radius = LV_RADIUS_CIRCLE;
    dot.bg_opa = LV_OPA_COVER;

    for (int i = 0; i < 4; i++) {
        const int32_t ny = y0 + s_node_y[i];
        const bool hot = st->node_hot[i];

        ld.p1.x = x0 + HUD_SPINE_W;
        ld.p1.y = ny;
        ld.p2.x = x0 + HUD_SPINE_W + (hot ? 22 : 18);
        ld.p2.y = ny;
        ld.width = hot ? 2 : 1;
        ld.color = hot ? st->accent : UI_COLOR_MUTED;
        lv_draw_line(layer, &ld);

        dot.bg_color = hot ? st->accent : UI_COLOR_WHITE;
        lv_area_t da = {
            x0 + HUD_SPINE_W - 4,
            ny - 4,
            x0 + HUD_SPINE_W + 3,
            ny + 3,
        };
        lv_draw_rect(layer, &dot, &da);
    }
}

static lv_obj_t *create_thin_bar(lv_obj_t *parent, int32_t x, int32_t y, int32_t w, lv_color_t col)
{
    lv_obj_t *trk = lv_obj_create(parent);
    lv_obj_set_pos(trk, x, y);
    lv_obj_set_size(trk, w, 2);
    lv_obj_set_style_bg_color(trk, UI_COLOR_TRACK, 0);
    lv_obj_set_style_bg_opa(trk, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(trk, 0, 0);
    lv_obj_set_style_radius(trk, 0, 0);
    lv_obj_clear_flag(trk, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *fill = lv_obj_create(parent);
    lv_obj_set_pos(fill, x, y);
    lv_obj_set_size(fill, 0, 2);
    lv_obj_set_style_bg_color(fill, col, 0);
    lv_obj_set_style_bg_opa(fill, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(fill, 0, 0);
    lv_obj_set_style_radius(fill, 0, 0);
    lv_obj_clear_flag(fill, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    return fill;
}

static void set_thin_bar(lv_obj_t *bar, int32_t max_w, float pct, lv_color_t col)
{
    if (pct < 0.0f) pct = 0.0f;
    if (pct > 100.0f) pct = 100.0f;
    int32_t w = (int32_t)lroundf((pct / 100.0f) * (float)max_w);
    if (w < 2 && pct > 0.5f) w = 2;
    ui_set_bar_if_changed(bar, w, col);
}

static void create_node_tag(lv_obj_t *parent, int32_t y, const char *idx_txt, const char *name_txt,
                            lv_obj_t **out_idx, lv_obj_t **out_name)
{
    lv_obj_t *idx = ui_create_label(parent, idx_txt, &lv_font_montserrat_14, UI_COLOR_RED, 3);
    lv_obj_set_pos(idx, HUD_RIGHT_X, y);
    lv_obj_t *nm = ui_create_label(parent, name_txt, &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(nm, HUD_RIGHT_X + 32, y);
    if (out_idx != NULL) {
        *out_idx = idx;
    }
    if (out_name != NULL) {
        *out_name = nm;
    }
}

void face_avionics_create(lv_obj_t *parent)
{
    lv_obj_set_style_bg_color(parent, UI_COLOR_BG_HUD, 0);
    lv_obj_set_style_bg_opa(parent, LV_OPA_COVER, 0);
    lv_obj_set_style_pad_all(parent, 0, 0);
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLLABLE);

    // 左侧纵贯光轴容器（宽 110 以允许引出线延伸到右侧锚点，背景仅左侧 84px）
    lv_obj_t *spine_bg = lv_obj_create(parent);
    lv_obj_set_pos(spine_bg, 0, 0);
    lv_obj_set_size(spine_bg, HUD_SPINE_W, UI_CONTENT_H);
    lv_obj_set_style_bg_color(spine_bg, UI_COLOR_BG_PURE, 0);
    lv_obj_set_style_bg_opa(spine_bg, LV_OPA_COVER, 0);
    lv_obj_set_style_border_color(spine_bg, UI_COLOR_RULE, 0);
    lv_obj_set_style_border_width(spine_bg, 1, 0);
    lv_obj_set_style_border_side(spine_bg, LV_BORDER_SIDE_RIGHT, 0);
    lv_obj_set_style_radius(spine_bg, 0, 0);
    lv_obj_clear_flag(spine_bg, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    // 静态标尺编号（每 160px 一个，清晰零开销）
    for (int32_t y = 24; y < UI_CONTENT_H - 40; y += 160) {
        char num[8];
        snprintf(num, sizeof(num), "%03d", (int)((y - 24) / 8));
        lv_obj_t *tl = ui_create_label(spine_bg, num, &lv_font_montserrat_14, UI_COLOR_DIM, 1);
        lv_obj_set_pos(tl, 12, y - 8);
    }

    s_ui.spine_st.red_y1 = 960;
    s_ui.spine_st.red_y2 = 1280;
    s_ui.spine_st.accent = UI_COLOR_RED;
    s_ui.spine_st.node_hot[0] = true;
    s_ui.spine_st.node_hot[1] = false;
    s_ui.spine_st.node_hot[2] = true;
    s_ui.spine_st.node_hot[3] = false;

    s_ui.spine_obj = lv_obj_create(parent);
    lv_obj_set_pos(s_ui.spine_obj, 0, 0);
    lv_obj_set_size(s_ui.spine_obj, HUD_SPINE_W + 28, UI_CONTENT_H);
    lv_obj_set_style_bg_opa(s_ui.spine_obj, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(s_ui.spine_obj, 0, 0);
    lv_obj_set_style_radius(s_ui.spine_obj, 0, 0);
    lv_obj_clear_flag(s_ui.spine_obj, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(s_ui.spine_obj, on_spine_draw_post, LV_EVENT_DRAW_POST, &s_ui.spine_st);

    // ======================== NODE 01: FRAME RATE / POWER ========================
    create_node_tag(parent, 82, "01", "FRAME RATE", &s_ui.node_idx_lbls[0], &s_ui.n1_tag);

    s_ui.n1_val = ui_create_label(parent, "148", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.n1_val, -3, 0);
    lv_obj_set_pos(s_ui.n1_val, HUD_RIGHT_X - 2, 118);

    s_ui.n1_unit = ui_create_label(parent, "FPS", &lv_font_montserrat_20, UI_COLOR_MUTED, 2);
    lv_obj_align_to(s_ui.n1_unit, s_ui.n1_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 10, -10);

    s_ui.n1_meta = ui_create_label(parent, "1% LOW 118    ETW ACTIVE", &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_set_pos(s_ui.n1_meta, HUD_RIGHT_X, 244);

    s_ui.n1_bar = create_thin_bar(parent, HUD_RIGHT_X, 282, HUD_RIGHT_W, UI_COLOR_RED);

    // ======================== NODE 02: CPU ========================
    create_node_tag(parent, 456, "02", "RYZEN 7 9850X3D", &s_ui.node_idx_lbls[1], &s_ui.n2_tag);

    s_ui.n2_val = ui_create_label(parent, "58", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.n2_val, -3, 0);
    lv_obj_set_pos(s_ui.n2_val, HUD_RIGHT_X - 2, 492);

    s_ui.n2_deg = ui_create_label(parent, "°C", &lv_font_montserrat_24, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.n2_deg, s_ui.n2_val, LV_ALIGN_OUT_RIGHT_TOP, 6, 8);

    s_ui.n2_meta = ui_create_label(parent, "LOAD 44%   5.18 GHz   64 W", &lv_font_montserrat_16, UI_COLOR_SILVER, 0);
    lv_obj_set_pos(s_ui.n2_meta, HUD_RIGHT_X, 616);

    s_ui.n2_bar = create_thin_bar(parent, HUD_RIGHT_X, 652, HUD_RIGHT_W, UI_COLOR_WHITE);

    s_ui.n2_chart = ui_create_mono_scope(parent, HUD_RIGHT_X, 678, HUD_RIGHT_W, 170,
                                         UI_COLOR_WHITE, &s_ui.n2_ser);

    // ======================== NODE 03: GPU ========================
    create_node_tag(parent, 968, "03", "RADEON RX 7800 XT", &s_ui.node_idx_lbls[2], &s_ui.n3_tag);

    s_ui.n3_val = ui_create_label(parent, "66", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.n3_val, -3, 0);
    lv_obj_set_pos(s_ui.n3_val, HUD_RIGHT_X - 2, 1004);

    s_ui.n3_deg = ui_create_label(parent, "°C", &lv_font_montserrat_24, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.n3_deg, s_ui.n3_val, LV_ALIGN_OUT_RIGHT_TOP, 6, 8);

    s_ui.n3_meta = ui_create_label(parent, "LOAD 80%   2610 MHz   215 W", &lv_font_montserrat_16, UI_COLOR_SILVER, 0);
    lv_obj_set_pos(s_ui.n3_meta, HUD_RIGHT_X, 1128);

    s_ui.n3_bar = create_thin_bar(parent, HUD_RIGHT_X, 1164, HUD_RIGHT_W, UI_COLOR_RED);

    s_ui.n3_chart = ui_create_mono_scope(parent, HUD_RIGHT_X, 1190, HUD_RIGHT_W, 170,
                                         UI_COLOR_RED, &s_ui.n3_ser);

    // ======================== NODE 04: MEMORY & POWER ========================
    create_node_tag(parent, 1470, "04", "MEMORY & POWER", &s_ui.node_idx_lbls[3], NULL);

    s_ui.n4_ram_lbl = ui_create_label(parent, "RAM    16.4 / 32 GB   51%", &lv_font_montserrat_16, UI_COLOR_WHITE, 1);
    lv_obj_set_pos(s_ui.n4_ram_lbl, HUD_RIGHT_X, 1514);
    s_ui.n4_ram_bar = create_thin_bar(parent, HUD_RIGHT_X, 1546, HUD_RIGHT_W, UI_COLOR_WHITE);

    s_ui.n4_vram_lbl = ui_create_label(parent, "VRAM   10.6 / 16 GB   66%", &lv_font_montserrat_16, UI_COLOR_WHITE, 1);
    lv_obj_set_pos(s_ui.n4_vram_lbl, HUD_RIGHT_X, 1576);
    s_ui.n4_vram_bar = create_thin_bar(parent, HUD_RIGHT_X, 1608, HUD_RIGHT_W, UI_COLOR_WHITE);

    lv_obj_t *tp_k = ui_create_label(parent, "TOTAL DRAW", &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(tp_k, HUD_RIGHT_X, 1662);
    s_ui.n4_pwr_lbl = ui_create_label(parent, "279W", &font_monolith_44, UI_COLOR_WHITE, 0);
    lv_obj_align(s_ui.n4_pwr_lbl, LV_ALIGN_TOP_RIGHT, -26, 1646);

    s_ui.last_hist_ver = UINT32_MAX;
    s_ui.last_cfg_ver = UINT32_MAX;
}

void face_avionics_update(const telemetry_snapshot_t *snap)
{
    const telemetry_metrics_t *m = &snap->smooth;
    const lv_color_t accent = ui_accent_color(snap->accent_rgb);
    char buf[64];

    if (snap->config_version != s_ui.last_cfg_ver) {
        s_ui.last_cfg_ver = snap->config_version;
        ui_label_set_text_if_changed(s_ui.n2_tag, snap->cpu_full);
        ui_label_set_text_if_changed(s_ui.n3_tag, snap->gpu_full);
        for (int i = 0; i < 4; i++) {
            if (s_ui.node_idx_lbls[i] != NULL) {
                ui_set_text_color_if_changed(s_ui.node_idx_lbls[i], accent);
            }
        }
        s_ui.spine_st.accent = accent;
        lv_chart_set_series_color(s_ui.n3_chart, s_ui.n3_ser, accent);
        lv_obj_invalidate(s_ui.spine_obj);
    }

    // 1. Node 01
    const bool has_fps = (m->fps > 1.0f);
    if (has_fps) {
        ui_label_set_text_if_changed(s_ui.n1_tag, "FRAME RATE");
        TEL_FORMAT(buf, m, TEL_FPS, "%d", (int)lroundf(m->fps));
        const bool v_chg = ui_label_set_text_if_changed(s_ui.n1_val, buf);
        const bool u_chg = ui_label_set_text_if_changed(s_ui.n1_unit, "FPS");
        if (v_chg || u_chg) {
            lv_obj_update_layout(s_ui.n1_val);
            lv_obj_align_to(s_ui.n1_unit, s_ui.n1_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 10, -10);
        }
        if (m->fps_1p_low > 1.0f) {
            TEL_FORMAT(buf, m, TEL_FPS_1P_LOW, "1%% LOW %d   ETW ACTIVE", (int)lroundf(m->fps_1p_low));
        } else {
            snprintf(buf, sizeof(buf), "1%% LOW --   ETW ACTIVE");
        }
        ui_label_set_text_if_changed(s_ui.n1_meta, buf);
        set_thin_bar(s_ui.n1_bar, HUD_RIGHT_W, (m->fps / 240.0f) * 100.0f, accent);
    } else {
        const float tw = telemetry_has(m, TEL_POWER) ? m->cpu_power_w + m->gpu_power_w : 0.0f;
        ui_label_set_text_if_changed(s_ui.n1_tag, "SYSTEM POWER");
        TEL_FORMAT(buf, m, TEL_POWER, "%d", (int)lroundf(tw));
        const bool v_chg = ui_label_set_text_if_changed(s_ui.n1_val, buf);
        const bool u_chg = ui_label_set_text_if_changed(s_ui.n1_unit, "W");
        if (v_chg || u_chg) {
            lv_obj_update_layout(s_ui.n1_val);
            lv_obj_align_to(s_ui.n1_unit, s_ui.n1_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 10, -10);
        }
        TEL_FORMAT(buf, m, TEL_POWER, "CPU %dW   GPU %dW",
                 (int)lroundf(m->cpu_power_w), (int)lroundf(m->gpu_power_w));
        ui_label_set_text_if_changed(s_ui.n1_meta, buf);
        set_thin_bar(s_ui.n1_bar, HUD_RIGHT_W, (tw / 400.0f) * 100.0f, UI_COLOR_WHITE);
    }

    // 2. Node 02 CPU
    TEL_FORMAT(buf, m, TEL_CPU_TEMP, "%d", (int)lroundf(m->cpu_temp));
    if (ui_label_set_text_if_changed(s_ui.n2_val, buf)) {
        lv_obj_update_layout(s_ui.n2_val);
        lv_obj_align_to(s_ui.n2_deg, s_ui.n2_val, LV_ALIGN_OUT_RIGHT_TOP, 6, 8);
    }
    ui_set_text_color_if_changed(s_ui.n2_val, ui_temp_color_thresh(m->cpu_temp, snap->cpu_alert_c));

    TEL_FORMAT(buf, m, TEL_CPU_USAGE | TEL_CPU_CLOCK_MHZ | TEL_CPU_POWER_W, "LOAD %d%%  %.2fGHz  %dW",
             (int)lroundf(m->cpu_usage), m->cpu_clock_mhz / 1000.0f, (int)lroundf(m->cpu_power_w));
    ui_label_set_text_if_changed(s_ui.n2_meta, buf);
    const bool cpu_temp_hot = (m->cpu_temp >= (float)snap->cpu_alert_c);
    const bool cpu_hot = (cpu_temp_hot || m->cpu_usage >= 85.0f);
    set_thin_bar(s_ui.n2_bar, HUD_RIGHT_W, m->cpu_usage, cpu_temp_hot ? UI_COLOR_RED : (cpu_hot ? accent : UI_COLOR_WHITE));

    // 3. Node 03 GPU
    TEL_FORMAT(buf, m, TEL_GPU_TEMP, "%d", (int)lroundf(m->gpu_temp));
    if (ui_label_set_text_if_changed(s_ui.n3_val, buf)) {
        lv_obj_update_layout(s_ui.n3_val);
        lv_obj_align_to(s_ui.n3_deg, s_ui.n3_val, LV_ALIGN_OUT_RIGHT_TOP, 6, 8);
    }
    ui_set_text_color_if_changed(s_ui.n3_val, ui_temp_color_thresh(m->gpu_temp, snap->gpu_alert_c));

    TEL_FORMAT(buf, m, TEL_GPU_USAGE | TEL_GPU_CLOCK_MHZ | TEL_GPU_POWER_W, "LOAD %d%%  %dMHz  %dW",
             (int)lroundf(m->gpu_usage), (int)lroundf(m->gpu_clock_mhz), (int)lroundf(m->gpu_power_w));
    ui_label_set_text_if_changed(s_ui.n3_meta, buf);
    const bool gpu_temp_hot = (m->gpu_temp >= (float)snap->gpu_alert_c);
    const bool gpu_hot = (gpu_temp_hot || m->gpu_usage >= 75.0f);
    set_thin_bar(s_ui.n3_bar, HUD_RIGHT_W, m->gpu_usage, gpu_temp_hot ? UI_COLOR_RED : (gpu_hot ? accent : UI_COLOR_WHITE));

    // 4. Node 04 Memory & Power
    const float ram_p = (m->ram_total_gb > 0.1f) ? (m->ram_used_gb / m->ram_total_gb * 100.0f) : 0.0f;
    TEL_FORMAT(buf, m, TEL_RAM, "RAM   %.1f/%.0fG  %d%%", m->ram_used_gb, m->ram_total_gb, (int)lroundf(ram_p));
    ui_label_set_text_if_changed(s_ui.n4_ram_lbl, buf);
    set_thin_bar(s_ui.n4_ram_bar, HUD_RIGHT_W, ram_p, ram_p >= 85.0f ? accent : UI_COLOR_WHITE);

    const float vram_p = (m->vram_total_gb > 0.1f) ? (m->vram_used_gb / m->vram_total_gb * 100.0f) : 0.0f;
    TEL_FORMAT(buf, m, TEL_VRAM, "VRAM  %.1f/%.0fG  %d%%", m->vram_used_gb, m->vram_total_gb, (int)lroundf(vram_p));
    ui_label_set_text_if_changed(s_ui.n4_vram_lbl, buf);
    set_thin_bar(s_ui.n4_vram_bar, HUD_RIGHT_W, vram_p, vram_p >= 85.0f ? accent : UI_COLOR_WHITE);

    TEL_FORMAT(buf, m, TEL_POWER, "%dW", (int)lroundf(m->cpu_power_w + m->gpu_power_w));
    ui_label_set_text_if_changed(s_ui.n4_pwr_lbl, buf);

    // 5. 动态光轴红色活跃区间（跟随当前最热/高负载的段：CPU 段或 GPU 段）
    int32_t new_y1, new_y2;
    if (m->gpu_usage >= m->cpu_usage) {
        new_y1 = 960;
        new_y2 = 960 + 60 + (int32_t)lroundf((m->gpu_usage / 100.0f) * 320.0f);
    } else {
        new_y1 = 450;
        new_y2 = 450 + 60 + (int32_t)lroundf((m->cpu_usage / 100.0f) * 320.0f);
    }
    const bool h0 = has_fps;
    const bool h1 = cpu_hot;
    const bool h2 = gpu_hot;
    const bool h3 = (ram_p >= 85.0f || vram_p >= 85.0f);

    if (new_y1 != s_ui.spine_st.red_y1 || new_y2 != s_ui.spine_st.red_y2 ||
        h0 != s_ui.spine_st.node_hot[0] || h1 != s_ui.spine_st.node_hot[1] ||
        h2 != s_ui.spine_st.node_hot[2] || h3 != s_ui.spine_st.node_hot[3]) {
        s_ui.spine_st.red_y1 = new_y1;
        s_ui.spine_st.red_y2 = new_y2;
        s_ui.spine_st.node_hot[0] = h0;
        s_ui.spine_st.node_hot[1] = h1;
        s_ui.spine_st.node_hot[2] = h2;
        s_ui.spine_st.node_hot[3] = h3;
        lv_obj_invalidate(s_ui.spine_obj);
    }

    // 6. History traces
    if (snap->hist_version != s_ui.last_hist_ver) {
        s_ui.last_hist_ver = snap->hist_version;
        for (int i = 0; i < TELEMETRY_HISTORY_LEN; i++) {
            lv_chart_set_value_by_id(s_ui.n2_chart, s_ui.n2_ser, i, snap->hist_cpu_usage[i] < 0 ? LV_CHART_POINT_NONE : snap->hist_cpu_usage[i]);
            lv_chart_set_value_by_id(s_ui.n3_chart, s_ui.n3_ser, i, snap->hist_gpu_usage[i] < 0 ? LV_CHART_POINT_NONE : snap->hist_gpu_usage[i]);
        }
        lv_chart_refresh(s_ui.n2_chart);
        lv_chart_refresh(s_ui.n3_chart);
    }
}
