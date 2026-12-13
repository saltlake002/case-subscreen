// -*- coding: utf-8 -*-
// 表盘 03「MATRIX / Nothing 点阵先锋」
// 纯黑 #000000 底 · 程序化 5x7 圆形点阵大数字 · 38x3 点阵条 · 32x14 点阵均衡器波形

#include "face_matrix.h"
#include "ui_theme.h"

#include <math.h>
#include <stdio.h>
#include <string.h>

#define MTX_MX      28
#define MTX_INNER_W (UI_SCREEN_W - MTX_MX * 2) // 384px

typedef struct {
    char text[16];
    int32_t pitch;
    int32_t diam;
    int32_t accent_from; // 从第几个字符起染强调色（-1 表示全白，0 表示全强调/告警）
    lv_color_t accent;
} dot_text_state_t;

typedef struct {
    int32_t lit_cols; // 0..38
    int32_t red_from; // >= 此列染强调色
    lv_color_t accent;
} dot_bar_state_t;

typedef struct {
    int16_t cols[32]; // 0..100
    int16_t red_above;
    lv_color_t accent;
} dot_hist_state_t;

typedef struct {
    // Hero
    lv_obj_t *hero_cap_l;
    lv_obj_t *hero_cap_r;
    lv_obj_t *hero_txt_obj;
    dot_text_state_t hero_txt;
    lv_obj_t *hero_bar_obj;
    dot_bar_state_t hero_bar;

    // CPU
    lv_obj_t *cpu_cap_l;
    lv_obj_t *cpu_cap_r;
    lv_obj_t *cpu_txt_obj;
    dot_text_state_t cpu_txt;
    lv_obj_t *cpu_stats;
    lv_obj_t *cpu_hist_obj;
    dot_hist_state_t cpu_hist;

    // GPU
    lv_obj_t *gpu_cap_l;
    lv_obj_t *gpu_cap_r;
    lv_obj_t *gpu_txt_obj;
    dot_text_state_t gpu_txt;
    lv_obj_t *gpu_stats;
    lv_obj_t *gpu_hist_obj;
    dot_hist_state_t gpu_hist;

    // Memory
    lv_obj_t *ram_cap_l;
    lv_obj_t *ram_cap_r;
    lv_obj_t *ram_bar_obj;
    dot_bar_state_t ram_bar;

    lv_obj_t *vram_cap_l;
    lv_obj_t *vram_cap_r;
    lv_obj_t *vram_bar_obj;
    dot_bar_state_t vram_bar;

    lv_obj_t *total_pwr_lbl;

    uint32_t last_hist_ver;
    uint32_t last_cfg_ver;
} matrix_ui_t;

static matrix_ui_t s_ui = {0};

// 5x7 位图字体（每行低 5 位为像素，bit4 为最左列；'d' 表示度数符号 °）
static const uint8_t *glyph_5x7(char ch, int *out_cols)
{
    static const uint8_t G_0[7] = {0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E};
    static const uint8_t G_1[7] = {0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E};
    static const uint8_t G_2[7] = {0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F};
    static const uint8_t G_3[7] = {0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E};
    static const uint8_t G_4[7] = {0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02};
    static const uint8_t G_5[7] = {0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E};
    static const uint8_t G_6[7] = {0x0E, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x0E};
    static const uint8_t G_7[7] = {0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08};
    static const uint8_t G_8[7] = {0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E};
    static const uint8_t G_9[7] = {0x0E, 0x11, 0x11, 0x0F, 0x01, 0x01, 0x0E};
    static const uint8_t G_D[7] = {0x0C, 0x12, 0x0C, 0x00, 0x00, 0x00, 0x00}; // °
    static const uint8_t G_C[7] = {0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E};
    static const uint8_t G_F[7] = {0x1F, 0x10, 0x1E, 0x10, 0x10, 0x10, 0x10};
    static const uint8_t G_P[7] = {0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10};
    static const uint8_t G_S[7] = {0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E};
    static const uint8_t G_W[7] = {0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11};
    static const uint8_t G_M[7] = {0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00}; // -
    static const uint8_t G_SP[7] = {0, 0, 0, 0, 0, 0, 0};

    *out_cols = 5;
    switch (ch) {
        case '0': return G_0;
        case '1': return G_1;
        case '2': return G_2;
        case '3': return G_3;
        case '4': return G_4;
        case '5': return G_5;
        case '6': return G_6;
        case '7': return G_7;
        case '8': return G_8;
        case '9': return G_9;
        case 'd': return G_D;
        case 'C': return G_C;
        case 'F': return G_F;
        case 'P': return G_P;
        case 'S': return G_S;
        case 'W': return G_W;
        case '-': return G_M;
        default:
            *out_cols = 2;
            return G_SP;
    }
}

static void on_dot_text_draw(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    dot_text_state_t *st = (dot_text_state_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    const int32_t x0 = coords.x1 + 2;
    const int32_t y0 = coords.y1 + 4;
    const int32_t pitch = st->pitch;
    const int32_t d = st->diam;

    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = LV_RADIUS_CIRCLE;
    rd.bg_opa = LV_OPA_COVER;

    int32_t ox = x0;
    const size_t len = strlen(st->text);
    for (size_t idx = 0; idx < len; idx++) {
        int cols = 5;
        const uint8_t *g = glyph_5x7(st->text[idx], &cols);
        const bool is_red = (st->accent_from >= 0 && (int32_t)idx >= st->accent_from);

        for (int r = 0; r < 7; r++) {
            const uint8_t row = g[r];
            for (int c = 0; c < cols; c++) {
                const bool on = (cols == 5) && ((row & (1U << (4 - c))) != 0);
                rd.bg_color = on ? (is_red ? st->accent : UI_COLOR_WHITE) : UI_COLOR_DOT_OFF;
                lv_area_t a = {
                    ox + c * pitch,
                    y0 + r * pitch,
                    ox + c * pitch + d - 1,
                    y0 + r * pitch + d - 1,
                };
                lv_draw_rect(layer, &rd, &a);
            }
        }
        ox += (cols + 1) * pitch;
    }
}

static void on_dot_bar_draw(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    dot_bar_state_t *st = (dot_bar_state_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    const int32_t x0 = coords.x1 + 2;
    const int32_t y0 = coords.y1 + 2;

    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = LV_RADIUS_CIRCLE;
    rd.bg_opa = LV_OPA_COVER;

    const int cols = 38;
    const int rows = 3;
    const int pitch = 10;
    const int d = 6;

    for (int x = 0; x < cols; x++) {
        const bool on = (x < st->lit_cols);
        rd.bg_color = on ? ((x >= st->red_from) ? st->accent : UI_COLOR_WHITE) : UI_COLOR_DOT_OFF;
        for (int y = 0; y < rows; y++) {
            lv_area_t a = {
                x0 + x * pitch,
                y0 + y * pitch,
                x0 + x * pitch + d - 1,
                y0 + y * pitch + d - 1,
            };
            lv_draw_rect(layer, &rd, &a);
        }
    }
}

static void on_dot_hist_draw(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    dot_hist_state_t *st = (dot_hist_state_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    const int32_t x0 = coords.x1 + 2;
    const int32_t y0 = coords.y1 + 4;

    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = LV_RADIUS_CIRCLE;
    rd.bg_opa = LV_OPA_COVER;

    const int cols = 32;
    const int rows = 14;
    const int xp = 12;
    const int yp = 14;
    const int d = 7;

    for (int x = 0; x < cols; x++) {
        int v = st->cols[x];
        if (v < 0) continue;
        if (v > 100) v = 100;
        int h_rows = (int)lroundf(((float)v / 100.0f) * (float)rows);
        if (h_rows < 1 && v > 0) h_rows = 1;

        for (int y = 0; y < rows; y++) {
            const int from_bot = rows - 1 - y;
            const bool on = (from_bot < h_rows);
            if (!on) {
                rd.bg_color = UI_COLOR_DOT_OFF;
            } else if (from_bot == h_rows - 1) {
                rd.bg_color = (v >= st->red_above) ? st->accent : UI_COLOR_WHITE;
            } else {
                rd.bg_color = UI_COLOR_MUTED;
            }

            lv_area_t a = {
                x0 + x * xp,
                y0 + y * yp,
                x0 + x * xp + d - 1,
                y0 + y * yp + d - 1,
            };
            lv_draw_rect(layer, &rd, &a);
        }
    }
}

static lv_obj_t *create_draw_box(lv_obj_t *parent, int32_t x, int32_t y, int32_t w, int32_t h,
                                 lv_event_cb_t cb, void *user_data)
{
    lv_obj_t *obj = lv_obj_create(parent);
    lv_obj_set_pos(obj, x, y);
    lv_obj_set_size(obj, w, h);
    lv_obj_set_style_bg_opa(obj, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(obj, 0, 0);
    lv_obj_set_style_radius(obj, 0, 0);
    lv_obj_set_style_pad_all(obj, 0, 0);
    lv_obj_clear_flag(obj, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(obj, cb, LV_EVENT_DRAW_POST, user_data);
    return obj;
}

static void set_dot_text(lv_obj_t *obj, dot_text_state_t *st, const char *txt,
                         int32_t accent_from, lv_color_t accent)
{
    if (strncmp(st->text, txt, sizeof(st->text) - 1) != 0 ||
        st->accent_from != accent_from ||
        !lv_color_eq(st->accent, accent)) {
        size_t n = strlen(txt);
        if (n >= sizeof(st->text)) {
            n = sizeof(st->text) - 1;
        }
        memcpy(st->text, txt, n);
        st->text[n] = '\0';
        st->accent_from = accent_from;
        st->accent = accent;
        lv_obj_invalidate(obj);
    }
}

static void set_dot_bar(lv_obj_t *obj, dot_bar_state_t *st, float frac)
{
    if (frac < 0.0f) frac = 0.0f;
    if (frac > 1.0f) frac = 1.0f;
    const int32_t lit = (int32_t)lroundf(frac * 38.0f);
    if (lit != st->lit_cols) {
        st->lit_cols = lit;
        lv_obj_invalidate(obj);
    }
}

void face_matrix_create(lv_obj_t *parent)
{
    lv_obj_set_style_bg_color(parent, UI_COLOR_BG_PURE, 0);
    lv_obj_set_style_bg_opa(parent, LV_OPA_COVER, 0);
    lv_obj_set_style_pad_all(parent, 0, 0);
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLLABLE);

    // ======================== HERO (y: 34 .. 346, Monolith v3.0 巨幅圆点阵数字) ========================
    s_ui.hero_cap_l = ui_create_label(parent, "FPS // ETW", &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(s_ui.hero_cap_l, MTX_MX, 36);
    s_ui.hero_cap_r = ui_create_label(parent, "1% LOW  118", &lv_font_montserrat_14, UI_COLOR_RED, 2);
    lv_obj_align(s_ui.hero_cap_r, LV_ALIGN_TOP_RIGHT, -MTX_MX, 36);

    s_ui.hero_txt.pitch = 15;
    s_ui.hero_txt.diam = 10;
    s_ui.hero_txt.accent_from = 3;
    s_ui.hero_txt.accent = UI_COLOR_RED;
    snprintf(s_ui.hero_txt.text, sizeof(s_ui.hero_txt.text), "148");
    s_ui.hero_txt_obj = create_draw_box(parent, MTX_MX, 84, MTX_INNER_W, 114,
                                        on_dot_text_draw, &s_ui.hero_txt);

    s_ui.hero_bar.lit_cols = 24;
    s_ui.hero_bar.red_from = 32;
    s_ui.hero_bar.accent = UI_COLOR_RED;
    s_ui.hero_bar_obj = create_draw_box(parent, MTX_MX, 232, MTX_INNER_W, 38,
                                        on_dot_bar_draw, &s_ui.hero_bar);

    ui_create_hairline(parent, MTX_MX, 304, MTX_INNER_W, UI_COLOR_RULE);

    // ======================== CPU MATRIX (y: 336 .. 884) ========================
    s_ui.cpu_cap_l = ui_create_label(parent, "CPU // 9850X3D", &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(s_ui.cpu_cap_l, MTX_MX, 338);
    s_ui.cpu_cap_r = ui_create_label(parent, "5.18 GHZ  64W", &lv_font_montserrat_14, UI_COLOR_SILVER, 2);
    lv_obj_align(s_ui.cpu_cap_r, LV_ALIGN_TOP_RIGHT, -MTX_MX, 338);

    s_ui.cpu_txt.pitch = 10;
    s_ui.cpu_txt.diam = 7;
    s_ui.cpu_txt.accent_from = 2;
    s_ui.cpu_txt.accent = UI_COLOR_RED;
    snprintf(s_ui.cpu_txt.text, sizeof(s_ui.cpu_txt.text), "58dC");
    s_ui.cpu_txt_obj = create_draw_box(parent, MTX_MX, 384, 248, 76,
                                       on_dot_text_draw, &s_ui.cpu_txt);

    s_ui.cpu_stats = ui_create_label(parent, "LOAD  44%\nTCTL  OK", &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_set_style_text_align(s_ui.cpu_stats, LV_TEXT_ALIGN_RIGHT, 0);
    lv_obj_set_style_text_line_space(s_ui.cpu_stats, 12, 0);
    lv_obj_align(s_ui.cpu_stats, LV_ALIGN_TOP_RIGHT, -MTX_MX, 392);

    s_ui.cpu_hist.red_above = 72;
    s_ui.cpu_hist.accent = UI_COLOR_RED;
    s_ui.cpu_hist_obj = create_draw_box(parent, MTX_MX, 496, MTX_INNER_W, 214,
                                        on_dot_hist_draw, &s_ui.cpu_hist);

    lv_obj_t *c_axis = ui_create_label(parent, "LOAD EQUALIZER // 32-SAMPLE MATRIX", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(c_axis, MTX_MX, 730);

    ui_create_hairline(parent, MTX_MX, 778, MTX_INNER_W, UI_COLOR_RULE);

    // ======================== GPU MATRIX (y: 810 .. 1358) ========================
    s_ui.gpu_cap_l = ui_create_label(parent, "GPU // RX 7800 XT", &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(s_ui.gpu_cap_l, MTX_MX, 812);
    s_ui.gpu_cap_r = ui_create_label(parent, "2610 MHZ  215W", &lv_font_montserrat_14, UI_COLOR_SILVER, 2);
    lv_obj_align(s_ui.gpu_cap_r, LV_ALIGN_TOP_RIGHT, -MTX_MX, 812);

    s_ui.gpu_txt.pitch = 10;
    s_ui.gpu_txt.diam = 7;
    s_ui.gpu_txt.accent_from = 2;
    s_ui.gpu_txt.accent = UI_COLOR_RED;
    snprintf(s_ui.gpu_txt.text, sizeof(s_ui.gpu_txt.text), "66dC");
    s_ui.gpu_txt_obj = create_draw_box(parent, MTX_MX, 858, 248, 76,
                                       on_dot_text_draw, &s_ui.gpu_txt);

    s_ui.gpu_stats = ui_create_label(parent, "LOAD  80%\nVRAM  10.6G", &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_set_style_text_align(s_ui.gpu_stats, LV_TEXT_ALIGN_RIGHT, 0);
    lv_obj_set_style_text_line_space(s_ui.gpu_stats, 12, 0);
    lv_obj_align(s_ui.gpu_stats, LV_ALIGN_TOP_RIGHT, -MTX_MX, 866);

    s_ui.gpu_hist.red_above = 80;
    s_ui.gpu_hist.accent = UI_COLOR_RED;
    s_ui.gpu_hist_obj = create_draw_box(parent, MTX_MX, 970, MTX_INNER_W, 214,
                                        on_dot_hist_draw, &s_ui.gpu_hist);

    lv_obj_t *g_axis = ui_create_label(parent, "GPU ENGINE // 32-SAMPLE MATRIX", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(g_axis, MTX_MX, 1204);

    ui_create_hairline(parent, MTX_MX, 1252, MTX_INNER_W, UI_COLOR_RULE);

    // ======================== MEMORY DOT BARS (y: 1290 .. 1800) ========================
    s_ui.ram_cap_l = ui_create_label(parent, "RAM // 16.4 / 32 GB", &lv_font_montserrat_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(s_ui.ram_cap_l, MTX_MX, 1296);
    s_ui.ram_cap_r = ui_create_label(parent, "51%", &lv_font_montserrat_16, UI_COLOR_WHITE, 2);
    lv_obj_align(s_ui.ram_cap_r, LV_ALIGN_TOP_RIGHT, -MTX_MX, 1294);

    s_ui.ram_bar.lit_cols = 19;
    s_ui.ram_bar.red_from = 32;
    s_ui.ram_bar.accent = UI_COLOR_RED;
    s_ui.ram_bar_obj = create_draw_box(parent, MTX_MX, 1340, MTX_INNER_W, 38,
                                       on_dot_bar_draw, &s_ui.ram_bar);

    s_ui.vram_cap_l = ui_create_label(parent, "VRAM // 10.6 / 16 GB", &lv_font_montserrat_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(s_ui.vram_cap_l, MTX_MX, 1442);
    s_ui.vram_cap_r = ui_create_label(parent, "66%", &lv_font_montserrat_16, UI_COLOR_WHITE, 2);
    lv_obj_align(s_ui.vram_cap_r, LV_ALIGN_TOP_RIGHT, -MTX_MX, 1440);

    s_ui.vram_bar.lit_cols = 25;
    s_ui.vram_bar.red_from = 30;
    s_ui.vram_bar.accent = UI_COLOR_RED;
    s_ui.vram_bar_obj = create_draw_box(parent, MTX_MX, 1486, MTX_INNER_W, 38,
                                        on_dot_bar_draw, &s_ui.vram_bar);

    ui_create_hairline(parent, MTX_MX, 1598, MTX_INNER_W, UI_COLOR_RULE);

    lv_obj_t *tp_k = ui_create_label(parent, "TOTAL POWER // PACKAGE", &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(tp_k, MTX_MX, 1662);
    lv_obj_t *tp_s = ui_create_label(parent, "MONOLITH MATRIX v3.0", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(tp_s, MTX_MX, 1694);

    s_ui.total_pwr_lbl = ui_create_label(parent, "279W", &font_monolith_44, UI_COLOR_WHITE, 0);
    lv_obj_align(s_ui.total_pwr_lbl, LV_ALIGN_TOP_RIGHT, -MTX_MX, 1658);

    s_ui.last_hist_ver = UINT32_MAX;
    s_ui.last_cfg_ver = UINT32_MAX;
}

void face_matrix_update(const telemetry_snapshot_t *snap)
{
    const telemetry_metrics_t *m = &snap->smooth;
    const lv_color_t accent = ui_accent_color(snap->accent_rgb);
    char buf[48];

    if (snap->config_version != s_ui.last_cfg_ver) {
        s_ui.last_cfg_ver = snap->config_version;
        snprintf(buf, sizeof(buf), "CPU // %s", snap->cpu_short);
        ui_label_set_text_if_changed(s_ui.cpu_cap_l, buf);
        snprintf(buf, sizeof(buf), "GPU // %s", snap->gpu_short);
        ui_label_set_text_if_changed(s_ui.gpu_cap_l, buf);

        s_ui.hero_bar.accent = accent;
        s_ui.cpu_hist.accent = accent;
        s_ui.gpu_hist.accent = accent;
        s_ui.ram_bar.accent = accent;
        s_ui.vram_bar.accent = accent;
        lv_obj_invalidate(s_ui.hero_bar_obj);
        lv_obj_invalidate(s_ui.cpu_hist_obj);
        lv_obj_invalidate(s_ui.gpu_hist_obj);
        lv_obj_invalidate(s_ui.ram_bar_obj);
        lv_obj_invalidate(s_ui.vram_bar_obj);
    }

    // 1. Hero dot text & bar
    if (m->fps > 1.0f) {
        const int fps_i = (int)lroundf(m->fps);
        ui_label_set_text_if_changed(s_ui.hero_cap_l, "FPS // ETW");
        if (m->fps_1p_low > 1.0f) {
            TEL_FORMAT(buf, m, TEL_FPS_1P_LOW, "1%% LOW  %d", (int)lroundf(m->fps_1p_low));
        } else {
            snprintf(buf, sizeof(buf), "1%% LOW  --");
        }
        ui_label_set_text_if_changed(s_ui.hero_cap_r, buf);
        ui_set_text_color_if_changed(s_ui.hero_cap_r, accent);

        TEL_FORMAT(buf, m, TEL_FPS, "%d", fps_i);
        s_ui.hero_txt.pitch = 15;
        s_ui.hero_txt.diam = 10;
        set_dot_text(s_ui.hero_txt_obj, &s_ui.hero_txt, buf, -1, accent);
        set_dot_bar(s_ui.hero_bar_obj, &s_ui.hero_bar, m->fps / 240.0f);
    } else {
        const float tw = telemetry_has(m, TEL_POWER) ? m->cpu_power_w + m->gpu_power_w : 0.0f;
        ui_label_set_text_if_changed(s_ui.hero_cap_l, "POWER // IDLE");
        TEL_FORMAT(buf, m, TEL_POWER, "CPU %dW  GPU %dW",
                 (int)lroundf(m->cpu_power_w), (int)lroundf(m->gpu_power_w));
        ui_label_set_text_if_changed(s_ui.hero_cap_r, buf);
        ui_set_text_color_if_changed(s_ui.hero_cap_r, UI_COLOR_SILVER);

        const int tw_i = (int)lroundf(tw);
        TEL_FORMAT(buf, m, TEL_POWER, "%dW", tw_i);
        const char *wpos = strchr(buf, 'W');
        const int32_t acc = (wpos != NULL) ? (int32_t)(wpos - buf) : -1;
        s_ui.hero_txt.pitch = (tw_i >= 1000) ? 12 : 15;
        s_ui.hero_txt.diam = (tw_i >= 1000) ? 8 : 10;
        set_dot_text(s_ui.hero_txt_obj, &s_ui.hero_txt, buf, acc, accent);
        set_dot_bar(s_ui.hero_bar_obj, &s_ui.hero_bar, tw / 400.0f);
    }

    // 2. CPU
    TEL_FORMAT(buf, m, TEL_CPU_CLOCK_MHZ | TEL_CPU_POWER_W, "%.2f GHZ  %dW", m->cpu_clock_mhz / 1000.0f, (int)lroundf(m->cpu_power_w));
    ui_label_set_text_if_changed(s_ui.cpu_cap_r, buf);

    const int ct = (int)lroundf(m->cpu_temp);
    const bool cpu_hot = (m->cpu_temp >= (float)snap->cpu_alert_c);
    TEL_FORMAT(buf, m, TEL_CPU_TEMP, "%ddC", ct);
    const char *cd = strchr(buf, 'd');
    const int32_t cpu_acc = cpu_hot ? 0 : ((cd != NULL) ? (int32_t)(cd - buf) : -1);
    set_dot_text(s_ui.cpu_txt_obj, &s_ui.cpu_txt, buf, cpu_acc, cpu_hot ? UI_COLOR_RED : accent);

    TEL_FORMAT(buf, m, TEL_CPU_USAGE | TEL_CPU_TEMP, "LOAD  %d%%\nTCTL  %s",
             (int)lroundf(m->cpu_usage), cpu_hot ? "HOT" : "OK");
    ui_label_set_text_if_changed(s_ui.cpu_stats, buf);

    // 3. GPU
    TEL_FORMAT(buf, m, TEL_GPU_CLOCK_MHZ | TEL_GPU_POWER_W, "%d MHZ  %dW", (int)lroundf(m->gpu_clock_mhz), (int)lroundf(m->gpu_power_w));
    ui_label_set_text_if_changed(s_ui.gpu_cap_r, buf);

    const int gt = (int)lroundf(m->gpu_temp);
    const bool gpu_hot = (m->gpu_temp >= (float)snap->gpu_alert_c);
    TEL_FORMAT(buf, m, TEL_GPU_TEMP, "%ddC", gt);
    const char *gd = strchr(buf, 'd');
    const int32_t gpu_acc = gpu_hot ? 0 : ((gd != NULL) ? (int32_t)(gd - buf) : -1);
    set_dot_text(s_ui.gpu_txt_obj, &s_ui.gpu_txt, buf, gpu_acc, gpu_hot ? UI_COLOR_RED : accent);

    TEL_FORMAT(buf, m, TEL_GPU_USAGE | TEL_VRAM_USED_GB, "LOAD  %d%%\nVRAM  %.1fG",
             (int)lroundf(m->gpu_usage), m->vram_used_gb);
    ui_label_set_text_if_changed(s_ui.gpu_stats, buf);

    // 4. Memory
    const float ram_f = (m->ram_total_gb > 0.1f) ? (m->ram_used_gb / m->ram_total_gb) : 0.0f;
    TEL_FORMAT(buf, m, TEL_RAM, "RAM // %.1f / %.0f GB", m->ram_used_gb, m->ram_total_gb);
    ui_label_set_text_if_changed(s_ui.ram_cap_l, buf);
    TEL_FORMAT(buf, m, TEL_RAM, "%d%%", (int)lroundf(ram_f * 100.0f));
    ui_label_set_text_if_changed(s_ui.ram_cap_r, buf);
    set_dot_bar(s_ui.ram_bar_obj, &s_ui.ram_bar, ram_f);

    const float vram_f = (m->vram_total_gb > 0.1f) ? (m->vram_used_gb / m->vram_total_gb) : 0.0f;
    TEL_FORMAT(buf, m, TEL_VRAM, "VRAM // %.1f / %.0f GB", m->vram_used_gb, m->vram_total_gb);
    ui_label_set_text_if_changed(s_ui.vram_cap_l, buf);
    TEL_FORMAT(buf, m, TEL_VRAM, "%d%%", (int)lroundf(vram_f * 100.0f));
    ui_label_set_text_if_changed(s_ui.vram_cap_r, buf);
    set_dot_bar(s_ui.vram_bar_obj, &s_ui.vram_bar, vram_f);

    TEL_FORMAT(buf, m, TEL_POWER, "%dW", (int)lroundf(m->cpu_power_w + m->gpu_power_w));
    ui_label_set_text_if_changed(s_ui.total_pwr_lbl, buf);

    // 5. Equalizer history matrices
    if (snap->hist_version != s_ui.last_hist_ver) {
        s_ui.last_hist_ver = snap->hist_version;
        const int start = TELEMETRY_HISTORY_LEN - 32;
        for (int i = 0; i < 32; i++) {
            s_ui.cpu_hist.cols[i] = snap->hist_cpu_usage[start + i];
            s_ui.gpu_hist.cols[i] = snap->hist_gpu_usage[start + i];
        }
        lv_obj_invalidate(s_ui.cpu_hist_obj);
        lv_obj_invalidate(s_ui.gpu_hist_obj);
    }
}
