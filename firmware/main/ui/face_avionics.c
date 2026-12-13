// -*- coding: utf-8 -*-
// 表盘 04「AVIONICS / 航电纵贯光轴 HUD」（与桌面悬浮副屏 Direct2D 1:1 对齐版）
// 左侧 84px 全高标尺光轴 + 柔光活动带 + 4 节点发光锚点 + 双栏 Hero 统计条 + 点状分隔线 + 5px 圆角进度条

#include "face_avionics.h"
#include "widgets/ui_scope.h"
#include "widgets/ui_base.h"

#include <math.h>
#include <stdlib.h>
#include <stdio.h>

#define HUD_SPINE_W   84
#define HUD_RIGHT_X   112
#define HUD_RIGHT_W   (UI_SCREEN_W - HUD_RIGHT_X - 26) // 302px

typedef struct {
    int32_t red_y1;
    int32_t red_y2;
    bool node_hot[4];
    bool node_alarm[4];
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
    lv_obj_t *n1_s1_k;
    lv_obj_t *n1_s1_v;
    lv_obj_t *n1_s1_u;
    lv_obj_t *n1_s2_k;
    lv_obj_t *n1_s2_v;
    lv_obj_t *n1_s2_u;
    ui_capsule_t n1_bar;

    // 02 CPU
    lv_obj_t *n2_tag;
    lv_obj_t *n2_val;
    lv_obj_t *n2_deg;
    lv_obj_t *n2_load_val;
    lv_obj_t *n2_state_val;
    lv_obj_t *n2_clk_lbl;
    lv_obj_t *n2_pwr_lbl;
    ui_capsule_t n2_bar;
    ui_scope_t n2_scope;

    // 03 GPU
    lv_obj_t *n3_tag;
    lv_obj_t *n3_val;
    lv_obj_t *n3_deg;
    lv_obj_t *n3_load_val;
    lv_obj_t *n3_state_val;
    lv_obj_t *n3_clk_lbl;
    lv_obj_t *n3_pwr_lbl;
    ui_capsule_t n3_bar;
    ui_scope_t n3_scope;

    // 04 Memory & Power
    lv_obj_t *n4_ram_lbl;
    lv_obj_t *n4_ram_pct;
    ui_capsule_t n4_ram_bar;
    lv_obj_t *n4_vram_lbl;
    lv_obj_t *n4_vram_pct;
    ui_capsule_t n4_vram_bar;
    lv_obj_t *n4_pwr_lbl;
    lv_obj_t *n4_pwr_unit;

    uint32_t last_hist_ver;
    uint32_t last_cfg_ver;
} avionics_ui_t;

static avionics_ui_t s_ui = {0};

static const int32_t s_node_y[4] = { 84, 478, 1014, 1544 };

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

    // 2. 动态主题色光轴活动区（14px 柔光底 + 4px 实心条）
    if (st->red_y2 > st->red_y1) {
        lv_draw_rect_dsc_t rd;
        lv_draw_rect_dsc_init(&rd);
        rd.bg_color = st->accent;
        rd.radius = 0;

        rd.bg_opa = LV_OPA_10;
        lv_area_t glow = {
            x0 + HUD_SPINE_W - 14,
            y0 + st->red_y1,
            x0 + HUD_SPINE_W - 1,
            y0 + st->red_y2,
        };
        lv_draw_rect(layer, &rd, &glow);

        rd.bg_opa = LV_OPA_COVER;
        lv_area_t bar = {
            x0 + HUD_SPINE_W - 4,
            y0 + st->red_y1,
            x0 + HUD_SPINE_W - 1,
            y0 + st->red_y2,
        };
        lv_draw_rect(layer, &rd, &bar);
    }

    // 3. 四个节点的水平引出线与发光锚点圆
    lv_draw_rect_dsc_t dot;
    lv_draw_rect_dsc_init(&dot);
    dot.radius = LV_RADIUS_CIRCLE;

    for (int i = 0; i < 4; i++) {
        const int32_t ny = y0 + s_node_y[i];
        const bool hot = st->node_hot[i];
        const bool alarm = st->node_alarm[i];
        const lv_color_t hi = alarm ? UI_COLOR_RED : st->accent;

        ld.p1.x = x0 + HUD_SPINE_W;
        ld.p1.y = ny;
        ld.p2.x = x0 + HUD_RIGHT_X - 8;
        ld.p2.y = ny;
        ld.width = 1;
        ld.color = hot ? hi : UI_COLOR_MUTED;
        lv_draw_line(layer, &ld);

        if (hot) {
            dot.bg_color = hi;
            dot.bg_opa = LV_OPA_20;
            lv_area_t halo = { x0 + HUD_SPINE_W - 9, ny - 9, x0 + HUD_SPINE_W + 8, ny + 8 };
            lv_draw_rect(layer, &dot, &halo);
        }

        dot.bg_opa = LV_OPA_COVER;
        dot.bg_color = hot ? hi : UI_COLOR_WHITE;
        lv_area_t da = { x0 + HUD_SPINE_W - 4, ny - 4, x0 + HUD_SPINE_W + 4, ny + 4 };
        lv_draw_rect(layer, &dot, &da);
    }
}

static void create_node_tag(lv_obj_t *parent, int32_t y, const char *idx_txt, const char *name_txt,
                            lv_obj_t **out_idx, lv_obj_t **out_name)
{
    lv_obj_t *idx = ui_create_label(parent, idx_txt, &font_monolith_14, UI_COLOR_RED, 1);
    lv_obj_set_pos(idx, HUD_RIGHT_X, y);
    lv_obj_t *nm = ui_create_label(parent, name_txt, &font_monolith_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(nm, HUD_RIGHT_X + 32, y);
    if (out_idx != NULL) *out_idx = idx;
    if (out_name != NULL) *out_name = nm;
}

static void create_hud_stat(lv_obj_t *parent, int32_t x, int32_t y,
                            const char *key, const char *val, const char *unit,
                            lv_obj_t **out_k, lv_obj_t **out_v, lv_obj_t **out_u)
{
    *out_k = ui_create_label(parent, key, &font_monolith_14, UI_COLOR_MUTED, 1);
    lv_obj_set_pos(*out_k, x, y);
    *out_v = ui_create_label(parent, val, &font_monolith_28, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(*out_v, x, y + 24);
    *out_u = ui_create_label(parent, unit, &font_monolith_14, UI_COLOR_MUTED, 1);
    lv_obj_align_to(*out_u, *out_v, LV_ALIGN_OUT_RIGHT_BOTTOM, 5, -4);
}

static void create_hud_kv(lv_obj_t *parent, int32_t x, int32_t y, int32_t w,
                          const char *key, const char *val, lv_color_t vcol,
                          lv_obj_t **out_val)
{
    lv_obj_t *k = ui_create_label(parent, key, &font_monolith_14, UI_COLOR_MUTED, 1);
    lv_obj_set_pos(k, x, y + 3);
    lv_obj_t *v = ui_create_label(parent, val, &font_monolith_16, vcol, 0);
    lv_obj_set_pos(v, x, y);
    lv_obj_set_width(v, w);
    lv_obj_set_style_text_align(v, LV_TEXT_ALIGN_RIGHT, 0);
    *out_val = v;
}

void face_avionics_create(lv_obj_t *parent)
{
    lv_obj_set_style_bg_color(parent, UI_COLOR_BG_HUD, 0);
    lv_obj_set_style_bg_opa(parent, LV_OPA_COVER, 0);
    lv_obj_set_style_pad_all(parent, 0, 0);
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLLABLE);

    // 左侧纵贯光轴容器
    lv_obj_t *spine_bg = lv_obj_create(parent);
    lv_obj_set_pos(spine_bg, 0, 0);
    lv_obj_set_size(spine_bg, HUD_SPINE_W, UI_CONTENT_H);
    lv_obj_set_style_bg_color(spine_bg, UI_COLOR_SURFACE, 0);
    lv_obj_set_style_bg_opa(spine_bg, LV_OPA_COVER, 0);
    lv_obj_set_style_border_color(spine_bg, UI_COLOR_RULE, 0);
    lv_obj_set_style_border_width(spine_bg, 1, 0);
    lv_obj_set_style_border_side(spine_bg, LV_BORDER_SIDE_RIGHT, 0);
    lv_obj_set_style_radius(spine_bg, 0, 0);
    lv_obj_set_style_pad_all(spine_bg, 0, 0);
    lv_obj_clear_flag(spine_bg, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    for (int32_t y = 24; y < UI_CONTENT_H - 24; y += 160) {
        char num[8];
        snprintf(num, sizeof(num), "%03d", (int)((y - 24) / 8));
        lv_obj_t *tl = ui_create_label(spine_bg, num, &font_monolith_14, UI_COLOR_MUTED, 1);
        lv_obj_set_pos(tl, 12, y - 9);
    }

    s_ui.spine_st.red_y1 = 996;
    s_ui.spine_st.red_y2 = 1280;
    s_ui.spine_st.accent = UI_COLOR_RED;
    s_ui.spine_st.node_hot[0] = true;
    s_ui.spine_st.node_hot[2] = true;

    s_ui.spine_obj = lv_obj_create(parent);
    lv_obj_set_pos(s_ui.spine_obj, 0, 0);
    lv_obj_set_size(s_ui.spine_obj, HUD_RIGHT_X, UI_CONTENT_H);
    lv_obj_set_style_bg_opa(s_ui.spine_obj, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(s_ui.spine_obj, 0, 0);
    lv_obj_set_style_radius(s_ui.spine_obj, 0, 0);
    lv_obj_set_style_pad_all(s_ui.spine_obj, 0, 0);
    lv_obj_clear_flag(s_ui.spine_obj, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(s_ui.spine_obj, on_spine_draw_post, LV_EVENT_DRAW_POST, &s_ui.spine_st);

    const int32_t kx = HUD_RIGHT_X + HUD_RIGHT_W - 130;

    // ======================== NODE 01: FRAME RATE / POWER (y: 74 .. 406) ========================
    create_node_tag(parent, 74, "01", "FRAME RATE", &s_ui.node_idx_lbls[0], &s_ui.n1_tag);

    s_ui.n1_val = ui_create_label(parent, "148", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.n1_val, -3, 0);
    lv_obj_set_pos(s_ui.n1_val, HUD_RIGHT_X - 2, 114);
    s_ui.n1_unit = ui_create_label(parent, "FPS", &font_monolith_20, UI_COLOR_RED, 2);
    lv_obj_align_to(s_ui.n1_unit, s_ui.n1_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 8, -8);

    create_hud_stat(parent, HUD_RIGHT_X, 240, "1% LOW", "118", "FPS",
                    &s_ui.n1_s1_k, &s_ui.n1_s1_v, &s_ui.n1_s1_u);
    ui_create_vline(parent, HUD_RIGHT_X + 140, 244, 50, UI_COLOR_RULE_DIM);
    create_hud_stat(parent, HUD_RIGHT_X + 158, 240, "FRAME TIME", "6.8", "MS",
                    &s_ui.n1_s2_k, &s_ui.n1_s2_v, &s_ui.n1_s2_u);

    s_ui.n1_bar = ui_create_capsule_bar(parent, HUD_RIGHT_X, 326, HUD_RIGHT_W, 5, UI_COLOR_RED);
    ui_create_dotted_rule(parent, HUD_RIGHT_X, 404, HUD_RIGHT_W);

    // ======================== NODE 02: CPU (y: 468 .. 938) ========================
    const int32_t c_y = 468;
    create_node_tag(parent, c_y, "02", "RYZEN 7 9850X3D", &s_ui.node_idx_lbls[1], &s_ui.n2_tag);

    s_ui.n2_val = ui_create_label(parent, "58", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.n2_val, -3, 0);
    lv_obj_set_pos(s_ui.n2_val, HUD_RIGHT_X - 2, c_y + 38);
    s_ui.n2_deg = ui_create_label(parent, "°C", &font_monolith_24, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.n2_deg, s_ui.n2_val, LV_ALIGN_OUT_RIGHT_TOP, 4, 6);

    create_hud_kv(parent, kx, c_y + 56, 130, "LOAD", "44%", UI_COLOR_WHITE,  &s_ui.n2_load_val);
    create_hud_kv(parent, kx, c_y + 92, 130, "TCTL", "OK",  UI_COLOR_SILVER, &s_ui.n2_state_val);

    s_ui.n2_clk_lbl = ui_create_label(parent, "5.18 GHz", &font_monolith_16, UI_COLOR_SILVER, 0);
    lv_obj_set_pos(s_ui.n2_clk_lbl, HUD_RIGHT_X, c_y + 168);
    s_ui.n2_pwr_lbl = ui_create_label(parent, "64 W", &font_monolith_16, UI_COLOR_SILVER, 0);
    lv_obj_align(s_ui.n2_pwr_lbl, LV_ALIGN_TOP_RIGHT, -26, c_y + 168);

    s_ui.n2_bar = ui_create_capsule_bar(parent, HUD_RIGHT_X, c_y + 206, HUD_RIGHT_W, 5, UI_COLOR_WHITE);
    ui_scope_create(parent, &s_ui.n2_scope, (ui_box_t){HUD_RIGHT_X, c_y + 236, HUD_RIGHT_W, 182},
                    UI_COLOR_WHITE, ui_scope_default_style());
    ui_create_dotted_rule(parent, HUD_RIGHT_X, c_y + 468, HUD_RIGHT_W);

    // ======================== NODE 03: GPU (y: 1004 .. 1474) ========================
    const int32_t g_y = 1004;
    create_node_tag(parent, g_y, "03", "RADEON RX 7800 XT", &s_ui.node_idx_lbls[2], &s_ui.n3_tag);

    s_ui.n3_val = ui_create_label(parent, "66", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.n3_val, -3, 0);
    lv_obj_set_pos(s_ui.n3_val, HUD_RIGHT_X - 2, g_y + 38);
    s_ui.n3_deg = ui_create_label(parent, "°C", &font_monolith_24, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.n3_deg, s_ui.n3_val, LV_ALIGN_OUT_RIGHT_TOP, 4, 6);

    create_hud_kv(parent, kx, g_y + 56, 130, "LOAD", "80%", UI_COLOR_RED,    &s_ui.n3_load_val);
    create_hud_kv(parent, kx, g_y + 92, 130, "EDGE", "OK",  UI_COLOR_SILVER, &s_ui.n3_state_val);

    s_ui.n3_clk_lbl = ui_create_label(parent, "2610 MHz", &font_monolith_16, UI_COLOR_SILVER, 0);
    lv_obj_set_pos(s_ui.n3_clk_lbl, HUD_RIGHT_X, g_y + 168);
    s_ui.n3_pwr_lbl = ui_create_label(parent, "215 W", &font_monolith_16, UI_COLOR_SILVER, 0);
    lv_obj_align(s_ui.n3_pwr_lbl, LV_ALIGN_TOP_RIGHT, -26, g_y + 168);

    s_ui.n3_bar = ui_create_capsule_bar(parent, HUD_RIGHT_X, g_y + 206, HUD_RIGHT_W, 5, UI_COLOR_RED);
    ui_scope_create(parent, &s_ui.n3_scope, (ui_box_t){HUD_RIGHT_X, g_y + 236, HUD_RIGHT_W, 182},
                    UI_COLOR_RED, ui_scope_default_style());
    ui_create_dotted_rule(parent, HUD_RIGHT_X, g_y + 468, HUD_RIGHT_W);

    // ======================== NODE 04: MEMORY & POWER (y: 1534 .. 1800) ========================
    create_node_tag(parent, 1534, "04", "MEMORY & POWER", &s_ui.node_idx_lbls[3], NULL);

    s_ui.n4_ram_lbl = ui_create_label(parent, "RAM   16.4/32G", &font_monolith_16, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_ui.n4_ram_lbl, HUD_RIGHT_X, 1582);
    s_ui.n4_ram_pct = ui_create_label(parent, "51%", &font_monolith_16, UI_COLOR_WHITE, 0);
    lv_obj_align(s_ui.n4_ram_pct, LV_ALIGN_TOP_RIGHT, -26, 1582);
    s_ui.n4_ram_bar = ui_create_capsule_bar(parent, HUD_RIGHT_X, 1616, HUD_RIGHT_W, 4, UI_COLOR_WHITE);

    s_ui.n4_vram_lbl = ui_create_label(parent, "VRAM  10.6/16G", &font_monolith_16, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_ui.n4_vram_lbl, HUD_RIGHT_X, 1648);
    s_ui.n4_vram_pct = ui_create_label(parent, "66%", &font_monolith_16, UI_COLOR_WHITE, 0);
    lv_obj_align(s_ui.n4_vram_pct, LV_ALIGN_TOP_RIGHT, -26, 1648);
    s_ui.n4_vram_bar = ui_create_capsule_bar(parent, HUD_RIGHT_X, 1682, HUD_RIGHT_W, 4, UI_COLOR_WHITE);

    lv_obj_t *tp_k = ui_create_label(parent, "TOTAL DRAW", &font_monolith_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(tp_k, HUD_RIGHT_X, 1744);
    s_ui.n4_pwr_unit = ui_create_label(parent, "W", &font_monolith_20, UI_COLOR_MUTED, 0);
    lv_obj_align(s_ui.n4_pwr_unit, LV_ALIGN_TOP_RIGHT, -26, 1742);
    s_ui.n4_pwr_lbl = ui_create_label(parent, "279", &font_monolith_44, UI_COLOR_WHITE, 0);
    lv_obj_align_to(s_ui.n4_pwr_lbl, s_ui.n4_pwr_unit, LV_ALIGN_OUT_LEFT_BOTTOM, -6, 4);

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
        ui_scope_set_color(&s_ui.n2_scope, UI_COLOR_WHITE);
        ui_scope_set_color(&s_ui.n3_scope, accent);
        lv_obj_invalidate(s_ui.spine_obj);
    }

    // 1. Node 01
    const bool has_fps = (m->fps > 1.0f);
    const float total_w = telemetry_has(m, TEL_POWER) ? (m->cpu_power_w + m->gpu_power_w) : 0.0f;
    if (has_fps) {
        ui_label_set_text_if_changed(s_ui.n1_tag, "FRAME RATE");
        TEL_FORMAT(buf, m, TEL_FPS, "%d", (int)lroundf(m->fps));
        const bool v_chg = ui_label_set_text_if_changed(s_ui.n1_val, buf);
        const bool u_chg = ui_label_set_text_if_changed(s_ui.n1_unit, "FPS");
        if (v_chg || u_chg) {
            lv_obj_update_layout(s_ui.n1_val);
            lv_obj_align_to(s_ui.n1_unit, s_ui.n1_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 8, -8);
        }
        ui_set_text_color_if_changed(s_ui.n1_unit, accent);

        ui_label_set_text_if_changed(s_ui.n1_s1_k, "1% LOW");
        if (m->fps_1p_low > 1.0f) {
            TEL_FORMAT(buf, m, TEL_FPS_1P_LOW, "%d", (int)lroundf(m->fps_1p_low));
        } else {
            snprintf(buf, sizeof(buf), "--");
        }
        if (ui_label_set_text_if_changed(s_ui.n1_s1_v, buf) | ui_label_set_text_if_changed(s_ui.n1_s1_u, "FPS")) {
            lv_obj_update_layout(s_ui.n1_s1_v);
            lv_obj_align_to(s_ui.n1_s1_u, s_ui.n1_s1_v, LV_ALIGN_OUT_RIGHT_BOTTOM, 5, -4);
        }

        ui_label_set_text_if_changed(s_ui.n1_s2_k, "FRAME TIME");
        TEL_FORMAT(buf, m, TEL_FPS, "%.1f", 1000.0f / (m->fps > 1.0f ? m->fps : 1.0f));
        if (ui_label_set_text_if_changed(s_ui.n1_s2_v, buf) | ui_label_set_text_if_changed(s_ui.n1_s2_u, "MS")) {
            lv_obj_update_layout(s_ui.n1_s2_v);
            lv_obj_align_to(s_ui.n1_s2_u, s_ui.n1_s2_v, LV_ALIGN_OUT_RIGHT_BOTTOM, 5, -4);
        }

        ui_set_capsule_bar(&s_ui.n1_bar, (m->fps / 240.0f) * 100.0f, accent);
    } else {
        ui_label_set_text_if_changed(s_ui.n1_tag, "SYSTEM POWER");
        TEL_FORMAT(buf, m, TEL_POWER, "%d", (int)lroundf(total_w));
        const bool v_chg = ui_label_set_text_if_changed(s_ui.n1_val, buf);
        const bool u_chg = ui_label_set_text_if_changed(s_ui.n1_unit, "W");
        if (v_chg || u_chg) {
            lv_obj_update_layout(s_ui.n1_val);
            lv_obj_align_to(s_ui.n1_unit, s_ui.n1_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 8, -8);
        }
        ui_set_text_color_if_changed(s_ui.n1_unit, accent);

        ui_label_set_text_if_changed(s_ui.n1_s1_k, "CPU PKG");
        TEL_FORMAT(buf, m, TEL_CPU_POWER_W, "%d", (int)lroundf(m->cpu_power_w));
        if (ui_label_set_text_if_changed(s_ui.n1_s1_v, buf) | ui_label_set_text_if_changed(s_ui.n1_s1_u, "W")) {
            lv_obj_update_layout(s_ui.n1_s1_v);
            lv_obj_align_to(s_ui.n1_s1_u, s_ui.n1_s1_v, LV_ALIGN_OUT_RIGHT_BOTTOM, 5, -4);
        }

        ui_label_set_text_if_changed(s_ui.n1_s2_k, "GPU BOARD");
        TEL_FORMAT(buf, m, TEL_GPU_POWER_W, "%d", (int)lroundf(m->gpu_power_w));
        if (ui_label_set_text_if_changed(s_ui.n1_s2_v, buf) | ui_label_set_text_if_changed(s_ui.n1_s2_u, "W")) {
            lv_obj_update_layout(s_ui.n1_s2_v);
            lv_obj_align_to(s_ui.n1_s2_u, s_ui.n1_s2_v, LV_ALIGN_OUT_RIGHT_BOTTOM, 5, -4);
        }

        ui_set_capsule_bar(&s_ui.n1_bar, (total_w / 400.0f) * 100.0f, UI_COLOR_WHITE);
    }

    // 2. Node 02 CPU
    const bool cpu_alarm = (m->cpu_temp >= (float)snap->cpu_alert_c);
    const bool cpu_hot = cpu_alarm || (m->cpu_usage >= 85.0f);
    const lv_color_t cpu_col = cpu_alarm ? UI_COLOR_RED : (cpu_hot ? accent : UI_COLOR_WHITE);
    TEL_FORMAT(buf, m, TEL_CPU_TEMP, "%d", (int)lroundf(m->cpu_temp));
    if (ui_label_set_text_if_changed(s_ui.n2_val, buf)) {
        lv_obj_update_layout(s_ui.n2_val);
        lv_obj_align_to(s_ui.n2_deg, s_ui.n2_val, LV_ALIGN_OUT_RIGHT_TOP, 4, 6);
    }
    ui_set_text_color_if_changed(s_ui.n2_val, cpu_alarm ? UI_COLOR_RED : UI_COLOR_WHITE);

    TEL_FORMAT(buf, m, TEL_CPU_USAGE, "%d%%", (int)lroundf(m->cpu_usage));
    ui_label_set_text_if_changed(s_ui.n2_load_val, buf);
    ui_set_text_color_if_changed(s_ui.n2_load_val, cpu_col);
    ui_label_set_text_if_changed(s_ui.n2_state_val, !telemetry_has(m, TEL_CPU_TEMP) ? "--" : (cpu_alarm ? "HOT" : "OK"));
    ui_set_text_color_if_changed(s_ui.n2_state_val, cpu_alarm ? UI_COLOR_RED : UI_COLOR_SILVER);

    TEL_FORMAT(buf, m, TEL_CPU_CLOCK_MHZ, "%.2f GHz", m->cpu_clock_mhz / 1000.0f);
    ui_label_set_text_if_changed(s_ui.n2_clk_lbl, buf);
    TEL_FORMAT(buf, m, TEL_CPU_POWER_W, "%d W", (int)lroundf(m->cpu_power_w));
    ui_label_set_text_if_changed(s_ui.n2_pwr_lbl, buf);
    ui_set_capsule_bar(&s_ui.n2_bar, m->cpu_usage, cpu_col);

    // 3. Node 03 GPU
    const bool gpu_alarm = (m->gpu_temp >= (float)snap->gpu_alert_c);
    const bool gpu_hot = gpu_alarm || (m->gpu_usage >= 75.0f);
    const lv_color_t gpu_col = gpu_alarm ? UI_COLOR_RED : (gpu_hot ? accent : UI_COLOR_WHITE);
    TEL_FORMAT(buf, m, TEL_GPU_TEMP, "%d", (int)lroundf(m->gpu_temp));
    if (ui_label_set_text_if_changed(s_ui.n3_val, buf)) {
        lv_obj_update_layout(s_ui.n3_val);
        lv_obj_align_to(s_ui.n3_deg, s_ui.n3_val, LV_ALIGN_OUT_RIGHT_TOP, 4, 6);
    }
    ui_set_text_color_if_changed(s_ui.n3_val, gpu_alarm ? UI_COLOR_RED : UI_COLOR_WHITE);

    TEL_FORMAT(buf, m, TEL_GPU_USAGE, "%d%%", (int)lroundf(m->gpu_usage));
    ui_label_set_text_if_changed(s_ui.n3_load_val, buf);
    ui_set_text_color_if_changed(s_ui.n3_load_val, gpu_col);
    ui_label_set_text_if_changed(s_ui.n3_state_val, !telemetry_has(m, TEL_GPU_TEMP) ? "--" : (gpu_alarm ? "HOT" : "OK"));
    ui_set_text_color_if_changed(s_ui.n3_state_val, gpu_alarm ? UI_COLOR_RED : UI_COLOR_SILVER);

    TEL_FORMAT(buf, m, TEL_GPU_CLOCK_MHZ, "%d MHz", (int)lroundf(m->gpu_clock_mhz));
    ui_label_set_text_if_changed(s_ui.n3_clk_lbl, buf);
    TEL_FORMAT(buf, m, TEL_GPU_POWER_W, "%d W", (int)lroundf(m->gpu_power_w));
    ui_label_set_text_if_changed(s_ui.n3_pwr_lbl, buf);
    ui_set_capsule_bar(&s_ui.n3_bar, m->gpu_usage, gpu_col);

    // 4. Node 04 Memory & Power
    const float ram_p = (m->ram_total_gb > 0.1f) ? (m->ram_used_gb / m->ram_total_gb * 100.0f) : 0.0f;
    TEL_FORMAT(buf, m, TEL_RAM, "RAM   %.1f/%.0fG", m->ram_used_gb, m->ram_total_gb);
    ui_label_set_text_if_changed(s_ui.n4_ram_lbl, buf);
    TEL_FORMAT(buf, m, TEL_RAM, "%d%%", (int)lroundf(ram_p));
    ui_label_set_text_if_changed(s_ui.n4_ram_pct, buf);
    ui_set_capsule_bar(&s_ui.n4_ram_bar, ram_p, ram_p >= 85.0f ? accent : UI_COLOR_WHITE);

    const float vram_p = (m->vram_total_gb > 0.1f) ? (m->vram_used_gb / m->vram_total_gb * 100.0f) : 0.0f;
    TEL_FORMAT(buf, m, TEL_VRAM, "VRAM  %.1f/%.0fG", m->vram_used_gb, m->vram_total_gb);
    ui_label_set_text_if_changed(s_ui.n4_vram_lbl, buf);
    TEL_FORMAT(buf, m, TEL_VRAM, "%d%%", (int)lroundf(vram_p));
    ui_label_set_text_if_changed(s_ui.n4_vram_pct, buf);
    ui_set_capsule_bar(&s_ui.n4_vram_bar, vram_p, vram_p >= 85.0f ? accent : UI_COLOR_WHITE);

    TEL_FORMAT(buf, m, TEL_POWER, "%d", (int)lroundf(total_w));
    if (ui_label_set_text_if_changed(s_ui.n4_pwr_lbl, buf)) {
        lv_obj_update_layout(s_ui.n4_pwr_lbl);
        lv_obj_align_to(s_ui.n4_pwr_lbl, s_ui.n4_pwr_unit, LV_ALIGN_OUT_LEFT_BOTTOM, -6, 4);
    }

    // 5. Left telemetry spine active band & nodes
    int32_t new_y1 = 996;
    int32_t new_y2 = 1260;
    if (m->gpu_usage >= m->cpu_usage) {
        new_y1 = 996;
        new_y2 = 996 + 64 + (int32_t)lroundf((m->gpu_usage / 100.0f) * 336.0f);
    } else {
        new_y1 = 460;
        new_y2 = 460 + 64 + (int32_t)lroundf((m->cpu_usage / 100.0f) * 336.0f);
    }
    const bool h0 = has_fps;
    const bool h1 = cpu_hot;
    const bool h2 = gpu_hot;
    const bool h3 = (ram_p >= 85.0f || vram_p >= 85.0f);
    if (abs(new_y1 - s_ui.spine_st.red_y1) >= 4 || abs(new_y2 - s_ui.spine_st.red_y2) >= 4 ||
        s_ui.spine_st.node_hot[0] != h0 || s_ui.spine_st.node_hot[1] != h1 ||
        s_ui.spine_st.node_hot[2] != h2 || s_ui.spine_st.node_hot[3] != h3 ||
        s_ui.spine_st.node_alarm[1] != cpu_alarm || s_ui.spine_st.node_alarm[2] != gpu_alarm) {
        s_ui.spine_st.red_y1 = new_y1;
        s_ui.spine_st.red_y2 = new_y2;
        s_ui.spine_st.node_hot[0] = h0;
        s_ui.spine_st.node_hot[1] = h1;
        s_ui.spine_st.node_hot[2] = h2;
        s_ui.spine_st.node_hot[3] = h3;
        s_ui.spine_st.node_alarm[0] = false;
        s_ui.spine_st.node_alarm[1] = cpu_alarm;
        s_ui.spine_st.node_alarm[2] = gpu_alarm;
        s_ui.spine_st.node_alarm[3] = false;
        lv_obj_invalidate(s_ui.spine_obj);
    }

    // 6. History traces
    if (snap->hist_version != s_ui.last_hist_ver) {
        s_ui.last_hist_ver = snap->hist_version;
        ui_scope_set_values(&s_ui.n2_scope, snap->hist_cpu_usage, TELEMETRY_HISTORY_LEN);
        ui_scope_set_values(&s_ui.n3_scope, snap->hist_gpu_usage, TELEMETRY_HISTORY_LEN);
    }
}
