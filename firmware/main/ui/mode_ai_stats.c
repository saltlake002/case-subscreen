// -*- coding: utf-8 -*-
// 05 TKN — AI 剩余额度与 Token 算力账本（440x1844 竖屏 · MATRIX 双层泛光精修版）
// 1. Codex (5H/7D) + Antigravity (4 窗)：大字号读数 + 38x3 双层泛光点阵 LED 进度条 + 柔光时间标尺
// 2. Token 总量（90D / 7D / 1D 切换）+ 38x2 泛光点阵占比条 + 三段构成点阵条 + Top 3 模型
// 3. 最近 30 天双通道霓虹泛光趋势图 + 峰值发光节点
// 4. 最近 98 天（14x7）双层泛光圆点活动热力图 + MATRIX 点状分隔线
#include "mode_ai_stats.h"
#include "widgets/ui_base.h"

#include <stdio.h>
#include <string.h>

#define DOTBAR_COLS  38
#define DOTBAR_PITCH 10
#define DOTBAR_DIAM  6

typedef struct {
    lv_obj_t *lbl;
    lv_obj_t *pct_lbl;
    lv_obj_t *rst_lbl;
    lv_obj_t *bar_canvas;
    int8_t    rem_pct;
    int8_t    pace_pct;
    uint8_t   provider;
} quota_row_t;

typedef struct {
    lv_obj_t *canvas;
    int32_t   lit_cols;
    lv_color_t color;
    uint8_t   rows;
} simple_dotbar_t;

typedef struct {
    lv_obj_t *name_lbl;
    lv_obj_t *val_lbl;
    simple_dotbar_t bar;
} model_row_t;

static uint8_t s_period = 0; // 0=90D, 1=7D, 2=TODAY
static lv_obj_t *s_per_btns[AI_PERIOD_COUNT] = {0};
static lv_obj_t *s_per_lbls[AI_PERIOD_COUNT] = {0};

static quota_row_t s_qrows[AI_QUOTA_SLOTS] = {0};

static lv_obj_t *s_total_lbl = NULL;
static lv_obj_t *s_sess_lbl = NULL;
static lv_obj_t *s_saved_lbl = NULL;
static lv_obj_t *s_agy_split_lbl = NULL;
static simple_dotbar_t s_agy_split_bar = {0};
static lv_obj_t *s_cdx_split_lbl = NULL;
static simple_dotbar_t s_cdx_split_bar = {0};

static lv_obj_t *s_type_canvas = NULL;
static int32_t s_type_cols_in = 0;
static int32_t s_type_cols_cache = 0;
static int32_t s_type_cols_out = 0;
static lv_obj_t *s_type_legend_lbl = NULL;

static model_row_t s_mrows[AI_MODEL_SLOTS] = {0};

static lv_obj_t *s_curve_canvas = NULL;
static lv_obj_t *s_heat_canvas = NULL;

static uint8_t s_curve_agy[AI_CURVE_DAYS] = {0};
static uint8_t s_curve_cdx[AI_CURVE_DAYS] = {0};
static uint8_t s_heat[AI_HEAT_DAYS] = {0};
static lv_color_t s_accent_col = {0};
static uint32_t s_last_ver = UINT32_MAX;
static uint8_t s_last_period = 0xFF;

static inline lv_color_t ui_amber_col(void)
{
    return ui_theme_is_light() ? lv_color_hex(0xD97706) : lv_color_hex(0xF59E0B);
}

static inline lv_color_t ui_green_col(void)
{
    return ui_theme_is_light() ? lv_color_hex(0x16A34A) : lv_color_hex(0x22C55E);
}

static void fmt_tok_k(uint64_t tok_k, char *buf, size_t sz)
{
    if (tok_k >= 1000000ULL) {
        snprintf(buf, sz, "%.2fB", (double)tok_k / 1000000.0);
    } else if (tok_k >= 1000ULL) {
        const double m = (double)tok_k / 1000.0;
        if (m >= 100.0) snprintf(buf, sz, "%.0fM", m);
        else snprintf(buf, sz, "%.1fM", m);
    } else if (tok_k > 0ULL) {
        snprintf(buf, sz, "%lluK", (unsigned long long)tok_k);
    } else {
        snprintf(buf, sz, "0");
    }
}

static void fmt_usd(uint32_t cents, char *buf, size_t sz)
{
    const double usd = (double)cents / 100.0;
    if (usd >= 1000.0) {
        snprintf(buf, sz, "$%.2fK", usd / 1000.0);
    } else if (usd >= 100.0) {
        snprintf(buf, sz, "$%.0f", usd);
    } else {
        snprintf(buf, sz, "$%.2f", usd);
    }
}

// 对齐 MATRIX ui_dots.c 的双层同心泛光 LED 绘制（亮/暗双主题均带柔和光晕；领头边缘列加强泛光与高光芯）
static inline void draw_dot_with_bloom(lv_layer_t *layer, int32_t x, int32_t y, int32_t d,
                                       lv_color_t col, bool lit, bool strong_bloom)
{
    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = LV_RADIUS_CIRCLE;
    rd.border_width = 0;

    const bool light = ui_theme_is_light();
    if (lit) {
        rd.bg_color = col;
        if (strong_bloom) {
            // 外层宽泛光 + 内层紧光晕（亮暗双主题自适应）
            rd.bg_opa = light ? 16 : 26;
            lv_area_t outer = { x - 3, y - 3, x + d + 2, y + d + 2 };
            lv_draw_rect(layer, &rd, &outer);

            rd.bg_opa = light ? 30 : 54;
            lv_area_t inner = { x - 2, y - 2, x + d + 1, y + d + 1 };
            lv_draw_rect(layer, &rd, &inner);

            // 领头列高光珠芯
            rd.bg_color = lv_color_mix(lv_color_hex(0xFFFFFF), col, light ? 45 : 90);
        } else {
            // 主体柔和光溢出（避免 10px 紧凑阵列糊连）
            rd.bg_opa = light ? 14 : 30;
            lv_area_t halo = { x - 2, y - 2, x + d + 1, y + d + 1 };
            lv_draw_rect(layer, &rd, &halo);
            rd.bg_color = col;
        }
    } else {
        rd.bg_color = UI_COLOR_DOT_OFF;
    }

    rd.bg_opa = LV_OPA_COVER;
    lv_area_t ca = { x, y, x + d - 1, y + d - 1 };
    lv_draw_rect(layer, &rd, &ca);
}

// 38x3 粗点阵 LED 额度横条（双层泛光 + 领头高光 + 柔光时间进度基准竖线）
static void quota_dotbar_draw_cb(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    const quota_row_t *qr = (const quota_row_t *)lv_event_get_user_data(e);
    if (qr == NULL) return;

    lv_layer_t *layer = lv_event_get_layer(e);
    lv_area_t box;
    lv_obj_get_coords(obj, &box);

    const int32_t rows = 3;
    const int32_t grid_w = (DOTBAR_COLS - 1) * DOTBAR_PITCH + DOTBAR_DIAM;
    const int32_t grid_h = (rows - 1) * DOTBAR_PITCH + DOTBAR_DIAM;
    const int32_t x0 = box.x1 + (lv_area_get_width(&box) - grid_w) / 2;
    const int32_t y0 = box.y1 + (lv_area_get_height(&box) - grid_h) / 2;

    const int32_t lit_cols = (qr->rem_pct > 0)
                                 ? (int32_t)(((int32_t)qr->rem_pct * DOTBAR_COLS + 50) / 100)
                                 : 0;
    const bool fast_burn = (qr->rem_pct >= 0 && qr->pace_pct >= 0) && (qr->rem_pct + 5 < qr->pace_pct);
    const bool light = ui_theme_is_light();

    lv_color_t lit_col;
    if (qr->rem_pct <= 15) {
        lit_col = UI_COLOR_RED;
    } else if (qr->rem_pct <= 30 || fast_burn) {
        lit_col = ui_amber_col();
    } else if (qr->provider == AI_PROV_ANTIGRAVITY) {
        lit_col = light ? lv_color_hex(0x5B4CE6) : lv_color_hex(0x8B7CF6);
    } else {
        lit_col = light ? lv_color_hex(0x2B303D) : lv_color_hex(0xD8DCE8);
    }

    for (int32_t c = 0; c < DOTBAR_COLS; c++) {
        const bool is_lit = (c < lit_cols);
        const bool is_head = (lit_cols > 0 && c == lit_cols - 1);
        const int32_t px = x0 + c * DOTBAR_PITCH;
        for (int32_t r = 0; r < rows; r++) {
            const int32_t py = y0 + r * DOTBAR_PITCH;
            draw_dot_with_bloom(layer, px, py, DOTBAR_DIAM, lit_col, is_lit, is_head);
        }
    }

    // 时间进度基准标尺（带柔和外发光光环，像光学刻线悬浮在点阵之上）
    if (qr->pace_pct > 1 && qr->pace_pct < 99) {
        const int32_t tx = x0 + (grid_w * (int32_t)qr->pace_pct) / 100;
        lv_draw_rect_dsc_t td;
        lv_draw_rect_dsc_init(&td);
        td.bg_color = UI_COLOR_WHITE;
        td.radius = 2;
        td.bg_opa = light ? 36 : 52;
        lv_area_t tg = { tx - 3, y0 - 4, tx + 2, y0 + grid_h + 3 };
        lv_draw_rect(layer, &td, &tg);

        td.radius = 1;
        td.bg_opa = LV_OPA_COVER;
        lv_area_t ta = { tx - 1, y0 - 3, tx, y0 + grid_h + 2 };
        lv_draw_rect(layer, &td, &ta);
    }
}

static void simple_dotbar_draw_cb(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    const simple_dotbar_t *sb = (const simple_dotbar_t *)lv_event_get_user_data(e);
    if (sb == NULL) return;
    lv_layer_t *layer = lv_event_get_layer(e);
    lv_area_t box;
    lv_obj_get_coords(obj, &box);

    const int32_t grid_w = (DOTBAR_COLS - 1) * DOTBAR_PITCH + DOTBAR_DIAM;
    const int32_t grid_h = ((int32_t)sb->rows - 1) * DOTBAR_PITCH + DOTBAR_DIAM;
    const int32_t x0 = box.x1 + (lv_area_get_width(&box) - grid_w) / 2;
    const int32_t y0 = box.y1 + (lv_area_get_height(&box) - grid_h) / 2;

    for (int32_t c = 0; c < DOTBAR_COLS; c++) {
        const bool is_lit = (c < sb->lit_cols);
        const bool is_head = (sb->lit_cols > 0 && c == sb->lit_cols - 1);
        const int32_t px = x0 + c * DOTBAR_PITCH;
        for (int32_t r = 0; r < (int32_t)sb->rows; r++) {
            draw_dot_with_bloom(layer, px, y0 + r * DOTBAR_PITCH, DOTBAR_DIAM, sb->color, is_lit, is_head);
        }
    }
}

static void type_dotbar_draw_cb(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    lv_layer_t *layer = lv_event_get_layer(e);
    lv_area_t box;
    lv_obj_get_coords(obj, &box);

    const int32_t grid_w = (DOTBAR_COLS - 1) * DOTBAR_PITCH + DOTBAR_DIAM;
    const int32_t grid_h = DOTBAR_PITCH + DOTBAR_DIAM;
    const int32_t x0 = box.x1 + (lv_area_get_width(&box) - grid_w) / 2;
    const int32_t y0 = box.y1 + (lv_area_get_height(&box) - grid_h) / 2;

    const lv_color_t c_in = lv_color_hex(0x94A3B8);
    const lv_color_t c_cache = ui_theme_is_light() ? lv_color_hex(0x64748B) : lv_color_hex(0x475569);
    const lv_color_t c_out = UI_COLOR_WHITE;

    for (int32_t c = 0; c < DOTBAR_COLS; c++) {
        bool lit = true;
        bool strong = false;
        lv_color_t col = UI_COLOR_DOT_OFF;
        if (c < s_type_cols_in) {
            col = c_in;
        } else if (c < s_type_cols_in + s_type_cols_cache) {
            col = c_cache;
        } else if (c < s_type_cols_in + s_type_cols_cache + s_type_cols_out) {
            col = c_out;
            strong = true;
        } else {
            lit = false;
        }
        const int32_t px = x0 + c * DOTBAR_PITCH;
        for (int32_t r = 0; r < 2; r++) {
            draw_dot_with_bloom(layer, px, y0 + r * DOTBAR_PITCH, DOTBAR_DIAM, col, lit, strong);
        }
    }
}

// 30 天双通道趋势图：双遍霓虹泛光描边 + 峰值发光 LED 节点
static void daily_curve_draw_cb(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    lv_layer_t *layer = lv_event_get_layer(e);
    lv_area_t box;
    lv_obj_get_coords(obj, &box);

    const int32_t w = lv_area_get_width(&box);
    const int32_t h = lv_area_get_height(&box);
    const int32_t pad_t = 18;
    const int32_t pad_b = 14;
    const int32_t plot_h = h - pad_t - pad_b;
    const bool light = ui_theme_is_light();

    // 柔和点状参考线（3 条水平虚线）
    lv_draw_rect_dsc_t gd;
    lv_draw_rect_dsc_init(&gd);
    gd.bg_color = UI_COLOR_RULE;
    gd.bg_opa = LV_OPA_70;
    gd.radius = LV_RADIUS_CIRCLE;
    for (int g = 0; g < 3; g++) {
        const int32_t gy = box.y1 + pad_t + (plot_h * g) / 2;
        for (int32_t gx = box.x1 + 8; gx < box.x2 - 8; gx += 12) {
            lv_area_t ga = { gx, gy, gx + 1, gy + 1 };
            lv_draw_rect(layer, &gd, &ga);
        }
    }

    const lv_color_t agy_col = light ? lv_color_hex(0x5B4CE6) : lv_color_hex(0x8B7CF6);
    const lv_color_t cdx_col = light ? lv_color_hex(0x22252E) : lv_color_hex(0xEAECEF);

    for (int s = 0; s < 2; s++) {
        const uint8_t *arr = (s == 0) ? s_curve_agy : s_curve_cdx;
        const lv_color_t col = (s == 0) ? agy_col : cdx_col;

        // 1. 面积柱形柔光底色
        lv_draw_rect_dsc_t ad;
        lv_draw_rect_dsc_init(&ad);
        ad.bg_color = col;
        ad.bg_opa = (s == 0) ? (light ? 30 : 40) : (light ? 20 : 28);
        ad.radius = 0;

        // 2. 霓虹外泛光宽线（6px 半透明辉光）
        lv_draw_line_dsc_t glow_ld;
        lv_draw_line_dsc_init(&glow_ld);
        glow_ld.color = col;
        glow_ld.width = 6;
        glow_ld.opa = light ? 28 : 48;
        glow_ld.round_start = 1;
        glow_ld.round_end = 1;

        // 3. 锐利核心折线（2px）
        lv_draw_line_dsc_t ld;
        lv_draw_line_dsc_init(&ld);
        ld.color = col;
        ld.width = 2;
        ld.opa = LV_OPA_COVER;
        ld.round_start = 1;
        ld.round_end = 1;

        int32_t prev_x = 0, prev_y = 0;
        int32_t peak_v = 0, peak_x = 0, peak_y = 0;
        for (uint32_t i = 0; i < AI_CURVE_DAYS; i++) {
            const int32_t x = box.x1 + (int32_t)((w - 16) * (int32_t)i / (int32_t)(AI_CURVE_DAYS - 1U)) + 8;
            const int32_t v = (arr[i] > 35U) ? 35 : (int32_t)arr[i];
            const int32_t y = box.y1 + pad_t + plot_h - (plot_h * v) / 35;
            if (v > peak_v) {
                peak_v = v;
                peak_x = x;
                peak_y = y;
            }
            if (v > 0) {
                lv_area_t bar = { x - 3, y, x + 3, box.y1 + pad_t + plot_h };
                lv_draw_rect(layer, &ad, &bar);
            }
            if (i > 0) {
                glow_ld.p1.x = prev_x; glow_ld.p1.y = prev_y;
                glow_ld.p2.x = x;      glow_ld.p2.y = y;
                lv_draw_line(layer, &glow_ld);

                ld.p1.x = prev_x; ld.p1.y = prev_y;
                ld.p2.x = x;      ld.p2.y = y;
                lv_draw_line(layer, &ld);
            }
            prev_x = x;
            prev_y = y;
        }

        // 4. 峰值发光 LED 标记点（双层同心光晕 + 亮芯）
        if (peak_v > 0) {
            draw_dot_with_bloom(layer, peak_x - 3, peak_y - 3, 6, col, true, true);
        }
    }
}

// 98 天活动圆点热力图：亮/暗双主题双层同心泛光 + 峰值高光珠芯
static void heatmap_draw_cb(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    lv_layer_t *layer = lv_event_get_layer(e);
    lv_area_t box;
    lv_obj_get_coords(obj, &box);

    const bool light = ui_theme_is_light();
    const lv_color_t pal_dark[5] = {
        lv_color_hex(0x181A22),
        lv_color_hex(0x0E3A6E),
        lv_color_hex(0x1360BA),
        lv_color_hex(0x2192FF),
        lv_color_hex(0x88D1FF),
    };
    const lv_color_t pal_light[5] = {
        lv_color_hex(0xE8EBF2),
        lv_color_hex(0xBDD8FF),
        lv_color_hex(0x6EB0FF),
        lv_color_hex(0x1E7AE6),
        lv_color_hex(0x0B4CA6),
    };
    const lv_color_t *pal = light ? pal_light : pal_dark;

    const int32_t pitch = 27;
    const int32_t rad = 9;
    const int32_t grid_w = (int32_t)(AI_HEAT_WEEKS - 1U) * pitch;
    const int32_t grid_h = 6 * pitch;
    const int32_t ox = box.x1 + (lv_area_get_width(&box) - grid_w) / 2;
    const int32_t oy = box.y1 + (lv_area_get_height(&box) - grid_h) / 2;

    lv_draw_rect_dsc_t dsc;
    lv_draw_rect_dsc_init(&dsc);
    dsc.radius = LV_RADIUS_CIRCLE;
    dsc.border_width = 0;

    for (uint32_t col = 0; col < AI_HEAT_WEEKS; col++) {
        for (uint32_t row = 0; row < 7U; row++) {
            const uint8_t lvl = s_heat[col * 7U + row];
            const uint8_t idx = (lvl > 4U) ? 4U : lvl;
            const int32_t cx = ox + (int32_t)col * pitch;
            const int32_t cy = oy + (int32_t)row * pitch;

            if (idx >= 2U) {
                dsc.bg_color = pal[idx];
                if (idx >= 3U) {
                    // 外层宽泛光
                    dsc.bg_opa = light ? (idx == 4U ? 20 : 14) : (idx == 4U ? 34 : 20);
                    lv_area_t oa = { cx - rad - 4, cy - rad - 4, cx + rad + 4, cy + rad + 4 };
                    lv_draw_rect(layer, &dsc, &oa);
                }
                // 内层柔和光晕
                dsc.bg_opa = light ? (idx == 4U ? 38 : 24) : (idx == 4U ? 66 : 36);
                lv_area_t ia = { cx - rad - 2, cy - rad - 2, cx + rad + 2, cy + rad + 2 };
                lv_draw_rect(layer, &dsc, &ia);
            }

            dsc.bg_color = pal[idx];
            dsc.bg_opa = LV_OPA_COVER;
            lv_area_t da = { cx - rad, cy - rad, cx + rad, cy + rad };
            lv_draw_rect(layer, &dsc, &da);

            // Level 4 峰值天加一颗微小镜面亮芯，呈现玻璃 LED 质感
            if (idx == 4U) {
                dsc.bg_color = lv_color_hex(0xFFFFFF);
                dsc.bg_opa = light ? 72 : 115;
                lv_area_t sp = { cx - 3, cy - 3, cx + 1, cy + 1 };
                lv_draw_rect(layer, &dsc, &sp);
            }
        }
    }
}

static void refresh_period_pills(void)
{
    for (uint8_t i = 0; i < AI_PERIOD_COUNT; i++) {
        if (s_per_btns[i] == NULL) continue;
        const bool act = (i == s_period);
        ui_set_bg_color_if_changed(s_per_btns[i], act ? s_accent_col : UI_COLOR_SURFACE);
        ui_set_text_color_if_changed(s_per_lbls[i], act ? lv_color_hex(0xFFFFFF) : UI_COLOR_MUTED);
    }
}

static void on_period_clicked(lv_event_t *e)
{
    const uint8_t idx = (uint8_t)(uintptr_t)lv_event_get_user_data(e);
    if (idx < AI_PERIOD_COUNT) {
        s_period = idx;
        refresh_period_pills();
        s_last_period = 0xFF;
    }
}

static void on_total_clicked(lv_event_t *e)
{
    (void)e;
    s_period = (uint8_t)((s_period + 1U) % AI_PERIOD_COUNT);
    refresh_period_pills();
    s_last_period = 0xFF;
}

static void create_quota_row(lv_obj_t *parent, uint8_t idx, int32_t y, const char *def_lbl, uint8_t prov)
{
    quota_row_t *qr = &s_qrows[idx];
    qr->rem_pct = -1;
    qr->pace_pct = -1;
    qr->provider = prov;

    // 放大字号：左侧窗名 20px、中右剩余百分比 28px、最右重置倒计时 20px
    qr->lbl = ui_create_label(parent, def_lbl, &font_monolith_20, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(qr->lbl, 24, y + 6);

    qr->pct_lbl = ui_create_label(parent, "--%", &font_monolith_28, UI_COLOR_WHITE, 0);
    lv_obj_align(qr->pct_lbl, LV_ALIGN_TOP_RIGHT, -112, y);

    qr->rst_lbl = ui_create_label(parent, "--", &font_monolith_20, UI_COLOR_MUTED, 0);
    lv_obj_align(qr->rst_lbl, LV_ALIGN_TOP_RIGHT, -24, y + 6);

    // 38x3 双层泛光点阵 LED 轨道（高 40px，上下留足 7px 泛光与标尺外扩，零裁剪）
    qr->bar_canvas = lv_obj_create(parent);
    lv_obj_set_pos(qr->bar_canvas, 16, y + 36);
    lv_obj_set_size(qr->bar_canvas, 408, 40);
    lv_obj_set_style_bg_opa(qr->bar_canvas, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(qr->bar_canvas, 0, 0);
    lv_obj_set_style_pad_all(qr->bar_canvas, 0, 0);
    lv_obj_clear_flag(qr->bar_canvas, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_event_cb(qr->bar_canvas, quota_dotbar_draw_cb, LV_EVENT_DRAW_MAIN, qr);
}

static void create_simple_dotbar(lv_obj_t *parent, simple_dotbar_t *sb, int32_t y, uint8_t rows, lv_color_t col)
{
    sb->lit_cols = 0;
    sb->rows = rows;
    sb->color = col;
    const int32_t h = (int32_t)(rows - 1U) * DOTBAR_PITCH + DOTBAR_DIAM + 10;
    sb->canvas = lv_obj_create(parent);
    lv_obj_set_pos(sb->canvas, 16, y - 2);
    lv_obj_set_size(sb->canvas, 408, h);
    lv_obj_set_style_bg_opa(sb->canvas, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(sb->canvas, 0, 0);
    lv_obj_set_style_pad_all(sb->canvas, 0, 0);
    lv_obj_clear_flag(sb->canvas, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_event_cb(sb->canvas, simple_dotbar_draw_cb, LV_EVENT_DRAW_MAIN, sb);
}

void mode_ai_stats_create(lv_obj_t *parent)
{
    s_accent_col = UI_COLOR_RED;
    s_period = 0;
    s_last_ver = UINT32_MAX;
    s_last_period = 0xFF;
    s_type_cols_in = 0;
    s_type_cols_cache = 0;
    s_type_cols_out = 0;
    memset(s_curve_agy, 0, sizeof(s_curve_agy));
    memset(s_curve_cdx, 0, sizeof(s_curve_cdx));
    memset(s_heat, 0, sizeof(s_heat));

    // 1. 顶部标题 + 周期切换胶囊（90D / 7D / 1D，y=0..58）
    lv_obj_t *hdr = ui_create_label(parent, "05 // QUOTA & TOKENS", &font_monolith_16, UI_COLOR_MUTED, 1);
    lv_obj_set_pos(hdr, 24, 22);

    static const char *per_names[AI_PERIOD_COUNT] = { "90D", "7D", "1D" };
    for (uint8_t i = 0; i < AI_PERIOD_COUNT; i++) {
        lv_obj_t *b = lv_button_create(parent);
        lv_obj_set_pos(b, 246 + (int32_t)i * 58, 14);
        lv_obj_set_size(b, 54, 34);
        lv_obj_set_style_bg_color(b, UI_COLOR_SURFACE, 0);
        lv_obj_set_style_bg_opa(b, LV_OPA_COVER, 0);
        lv_obj_set_style_border_color(b, UI_COLOR_RULE, 0);
        lv_obj_set_style_border_width(b, 1, 0);
        lv_obj_set_style_radius(b, 6, 0);
        lv_obj_set_style_shadow_width(b, 0, 0);
        lv_obj_set_style_pad_all(b, 0, 0);
        lv_obj_add_event_cb(b, on_period_clicked, LV_EVENT_CLICKED, (void *)(uintptr_t)i);
        s_per_btns[i] = b;

        lv_obj_t *l = ui_create_label(b, per_names[i], &font_monolith_16, UI_COLOR_MUTED, 1);
        lv_obj_center(l);
        s_per_lbls[i] = l;
    }
    refresh_period_pills();
    ui_create_dotted_rule(parent, 24, 58, 392);

    // 2. 剩余额度区（y=70..680，行距 90px，大字号标题与读数）
    lv_obj_t *c_hdr = ui_create_label(parent, "CODEX QUOTA", &font_monolith_20, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(c_hdr, 24, 70);
    create_quota_row(parent, 0, 102, "SESSION 5H", AI_PROV_CODEX);
    create_quota_row(parent, 1, 192, "WEEKLY 7D",  AI_PROV_CODEX);

    lv_obj_t *a_hdr = ui_create_label(parent, "ANTIGRAVITY QUOTA", &font_monolith_20, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(a_hdr, 24, 288);
    create_quota_row(parent, 2, 320, "GEMINI 5H",     AI_PROV_ANTIGRAVITY);
    create_quota_row(parent, 3, 410, "GEMINI 7D",     AI_PROV_ANTIGRAVITY);
    create_quota_row(parent, 4, 500, "CLAUDE/GPT 5H", AI_PROV_ANTIGRAVITY);
    create_quota_row(parent, 5, 590, "CLAUDE/GPT 7D", AI_PROV_ANTIGRAVITY);

    ui_create_dotted_rule(parent, 24, 680, 392);

    // 3. Token 总量与点阵构成（y=694..1194）
    s_total_lbl = ui_create_label(parent, "0", &font_monolith_44, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_total_lbl, 24, 694);
    lv_obj_add_flag(s_total_lbl, LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(s_total_lbl, on_total_clicked, LV_EVENT_CLICKED, NULL);

    s_sess_lbl = ui_create_label(parent, "0 SESSIONS", &font_monolith_20, UI_COLOR_MUTED, 0);
    lv_obj_align(s_sess_lbl, LV_ALIGN_TOP_RIGHT, -24, 694);

    s_saved_lbl = ui_create_label(parent, "SAVED $0", &font_monolith_20, ui_green_col(), 0);
    lv_obj_align(s_saved_lbl, LV_ALIGN_TOP_RIGHT, -24, 722);

    // Antigravity vs Codex 38x2 泛光点阵占比条
    s_agy_split_lbl = ui_create_label(parent, "ANTIGRAVITY  --", &font_monolith_20, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_agy_split_lbl, 24, 762);
    create_simple_dotbar(parent, &s_agy_split_bar, 790, 2, lv_color_hex(0x8B7CF6));

    s_cdx_split_lbl = ui_create_label(parent, "CODEX  --", &font_monolith_20, UI_COLOR_MUTED, 0);
    lv_obj_set_pos(s_cdx_split_lbl, 24, 826);
    create_simple_dotbar(parent, &s_cdx_split_bar, 854, 2, UI_COLOR_WHITE);

    // 三段构成点阵条（Input / Cache / Output）
    s_type_canvas = lv_obj_create(parent);
    lv_obj_set_pos(s_type_canvas, 16, 890);
    lv_obj_set_size(s_type_canvas, 408, 26);
    lv_obj_set_style_bg_opa(s_type_canvas, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(s_type_canvas, 0, 0);
    lv_obj_set_style_pad_all(s_type_canvas, 0, 0);
    lv_obj_clear_flag(s_type_canvas, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_event_cb(s_type_canvas, type_dotbar_draw_cb, LV_EVENT_DRAW_MAIN, NULL);

    s_type_legend_lbl = ui_create_label(parent, "IN --  •  CACHE --  •  OUT --", &font_monolith_16, UI_COLOR_MUTED, 0);
    lv_obj_set_pos(s_type_legend_lbl, 24, 920);

    // Top 3 模型排行（大字号模型名 + 单行泛光点阵条，行距 70px）
    lv_obj_t *m_hdr = ui_create_label(parent, "TOP MODELS  /  90D", &font_monolith_20, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(m_hdr, 24, 958);
    for (uint8_t i = 0; i < AI_MODEL_SLOTS; i++) {
        const int32_t my = 992 + (int32_t)i * 70;
        s_mrows[i].name_lbl = ui_create_label(parent, "--", &font_monolith_20, UI_COLOR_WHITE, 0);
        lv_obj_set_pos(s_mrows[i].name_lbl, 24, my);

        s_mrows[i].val_lbl = ui_create_label(parent, "--", &font_monolith_16, UI_COLOR_MUTED, 0);
        lv_obj_align(s_mrows[i].val_lbl, LV_ALIGN_TOP_RIGHT, -24, my + 4);

        create_simple_dotbar(parent, &s_mrows[i].bar, my + 32, 1, lv_color_hex(0x8B7CF6));
    }

    ui_create_dotted_rule(parent, 24, 1194, 392);

    // 4. 每日 Token 30D 霓虹泛光双线趋势图（y=1210..1522，高 278px）
    lv_obj_t *ch = ui_create_label(parent, "DAILY TOKENS • 30D", &font_monolith_20, UI_COLOR_MUTED, 1);
    lv_obj_set_pos(ch, 24, 1210);
    lv_obj_t *cl = ui_create_label(parent, "AGY / CDX", &font_monolith_16, UI_COLOR_MUTED, 1);
    lv_obj_align(cl, LV_ALIGN_TOP_RIGHT, -24, 1214);

    s_curve_canvas = lv_obj_create(parent);
    lv_obj_set_pos(s_curve_canvas, 24, 1244);
    lv_obj_set_size(s_curve_canvas, 392, 278);
    lv_obj_set_style_bg_color(s_curve_canvas, UI_COLOR_SURFACE, 0);
    lv_obj_set_style_bg_opa(s_curve_canvas, LV_OPA_COVER, 0);
    lv_obj_set_style_border_color(s_curve_canvas, UI_COLOR_RULE, 0);
    lv_obj_set_style_border_width(s_curve_canvas, 1, 0);
    lv_obj_set_style_radius(s_curve_canvas, 10, 0);
    lv_obj_set_style_pad_all(s_curve_canvas, 0, 0);
    lv_obj_clear_flag(s_curve_canvas, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_event_cb(s_curve_canvas, daily_curve_draw_cb, LV_EVENT_DRAW_MAIN, NULL);

    ui_create_dotted_rule(parent, 24, 1540, 392);

    // 5. Token 活动圆点热力图（14 周 x 7 天 = 98 天，双层泛光 + 居中精简，y=1556..1820）
    lv_obj_t *hh = ui_create_label(parent, "TOKEN ACTIVITY", &font_monolith_20, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(hh, 24, 1556);
    lv_obj_t *hr = ui_create_label(parent, "LAST 98 DAYS", &font_monolith_16, UI_COLOR_MUTED, 1);
    lv_obj_align(hr, LV_ALIGN_TOP_RIGHT, -24, 1560);

    lv_obj_t *hcard = lv_obj_create(parent);
    lv_obj_set_pos(hcard, 24, 1592);
    lv_obj_set_size(hcard, 392, 228);
    lv_obj_set_style_bg_color(hcard, UI_COLOR_SURFACE, 0);
    lv_obj_set_style_bg_opa(hcard, LV_OPA_COVER, 0);
    lv_obj_set_style_border_color(hcard, UI_COLOR_RULE, 0);
    lv_obj_set_style_border_width(hcard, 1, 0);
    lv_obj_set_style_radius(hcard, 10, 0);
    lv_obj_set_style_pad_all(hcard, 0, 0);
    lv_obj_clear_flag(hcard, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);

    s_heat_canvas = lv_obj_create(hcard);
    lv_obj_set_pos(s_heat_canvas, 4, 4);
    lv_obj_set_size(s_heat_canvas, 384, 220);
    lv_obj_set_style_bg_opa(s_heat_canvas, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(s_heat_canvas, 0, 0);
    lv_obj_set_style_pad_all(s_heat_canvas, 0, 0);
    lv_obj_clear_flag(s_heat_canvas, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_event_cb(s_heat_canvas, heatmap_draw_cb, LV_EVENT_DRAW_MAIN, NULL);
}

static void update_simple_dotbar(simple_dotbar_t *sb, int32_t pct, lv_color_t col)
{
    const int32_t cols = (pct > 0) ? (int32_t)((pct * DOTBAR_COLS + 50) / 100) : 0;
    const bool diff = (sb->lit_cols != cols ||
                       sb->color.red != col.red || sb->color.green != col.green || sb->color.blue != col.blue);
    sb->lit_cols = cols;
    sb->color = col;
    if (diff && sb->canvas != NULL) {
        lv_obj_invalidate(sb->canvas);
    }
}

void mode_ai_stats_update(const ai_snapshot_t *ai, const telemetry_snapshot_t *tel)
{
    if (ai == NULL || tel == NULL || s_total_lbl == NULL) return;
    const lv_color_t new_acc = ui_accent_color(tel->accent_rgb);
    if (new_acc.red != s_accent_col.red || new_acc.green != s_accent_col.green || new_acc.blue != s_accent_col.blue) {
        s_accent_col = new_acc;
        refresh_period_pills();
    }

    if (ai->version == s_last_ver && s_period == s_last_period) {
        return;
    }
    s_last_ver = ai->version;
    s_last_period = s_period;

    // 1. 刷新 6 条 38x3 点阵额度条
    for (uint8_t i = 0; i < AI_QUOTA_SLOTS; i++) {
        const ai_quota_slot_t *q = &ai->quotas[i];
        quota_row_t *qr = &s_qrows[i];
        const bool bar_changed = (qr->rem_pct != q->rem_pct || qr->pace_pct != q->pace_pct || qr->provider != q->provider);
        qr->rem_pct = q->rem_pct;
        qr->pace_pct = q->pace_pct;
        qr->provider = q->provider;

        ui_label_set_text_if_changed(qr->lbl, q->label[0] ? q->label : "--");
        char pbuf[16];
        if (q->rem_pct >= 0) {
            snprintf(pbuf, sizeof(pbuf), "%d%%", (int)q->rem_pct);
            const lv_color_t pc = (q->rem_pct <= 15) ? UI_COLOR_RED :
                                  (q->rem_pct <= 30) ? ui_amber_col() : UI_COLOR_WHITE;
            ui_set_text_color_if_changed(qr->pct_lbl, pc);
        } else {
            snprintf(pbuf, sizeof(pbuf), "--");
            ui_set_text_color_if_changed(qr->pct_lbl, UI_COLOR_DIM);
        }
        ui_label_set_text_if_changed(qr->pct_lbl, pbuf);
        ui_label_set_text_if_changed(qr->rst_lbl, q->reset_str[0] ? q->reset_str : "--");
        if (bar_changed && qr->bar_canvas != NULL) {
            lv_obj_invalidate(qr->bar_canvas);
        }
    }

    // 2. 刷新选定周期的 Token 统计
    const bool valid = (ai->usage_mask & (1U << s_period)) != 0;
    const ai_usage_period_t *p = &ai->periods[s_period];
    char tbuf[20], sbuf[28], svbuf[28];
    fmt_tok_k(p->total_k, tbuf, sizeof(tbuf));
    ui_label_set_text_if_changed(s_total_lbl, valid ? tbuf : "--");

    snprintf(sbuf, sizeof(sbuf), "%lu SESSIONS", (unsigned long)p->sessions);
    ui_label_set_text_if_changed(s_sess_lbl, valid ? sbuf : "-- SESSIONS");

    char usd_sv[16];
    fmt_usd(p->saved_cents, usd_sv, sizeof(usd_sv));
    snprintf(svbuf, sizeof(svbuf), "SAVED %s", usd_sv);
    ui_label_set_text_if_changed(s_saved_lbl, valid ? svbuf : "SAVED --");

    const uint64_t split_tot = p->agy_k + p->codex_k;
    const int32_t agy_pct = (split_tot > 0) ? (int32_t)((p->agy_k * 100ULL) / split_tot) : 0;
    const int32_t cdx_pct = (split_tot > 0) ? (100 - agy_pct) : 0;

    char atok[16], ctok[16], line[48];
    fmt_tok_k(p->agy_k, atok, sizeof(atok));
    fmt_tok_k(p->codex_k, ctok, sizeof(ctok));
    snprintf(line, sizeof(line), "ANTIGRAVITY  %s (%d%%)", atok, (int)agy_pct);
    ui_label_set_text_if_changed(s_agy_split_lbl, valid ? line : "ANTIGRAVITY  --");
    update_simple_dotbar(&s_agy_split_bar, agy_pct,
                         ui_theme_is_light() ? lv_color_hex(0x5B4CE6) : lv_color_hex(0x8B7CF6));

    snprintf(line, sizeof(line), "CODEX  %s (%d%%)", ctok, (int)cdx_pct);
    ui_label_set_text_if_changed(s_cdx_split_lbl, valid ? line : "CODEX  --");
    update_simple_dotbar(&s_cdx_split_bar, cdx_pct, UI_COLOR_WHITE);

    // 三段构成点阵条
    const uint64_t tsum = p->input_k + p->cache_k + p->output_k;
    int32_t cin = 0, ccache = 0, cout = 0;
    if (tsum > 0) {
        cin = (int32_t)((p->input_k * (uint64_t)DOTBAR_COLS + tsum / 2ULL) / tsum);
        cout = (int32_t)((p->output_k * (uint64_t)DOTBAR_COLS + tsum / 2ULL) / tsum);
        if (p->input_k > 0 && cin < 1) cin = 1;
        if (p->output_k > 0 && cout < 1) cout = 1;
        ccache = DOTBAR_COLS - cin - cout;
        if (ccache < 0) ccache = 0;
    }
    if (cin != s_type_cols_in || ccache != s_type_cols_cache || cout != s_type_cols_out) {
        s_type_cols_in = cin;
        s_type_cols_cache = ccache;
        s_type_cols_out = cout;
        if (s_type_canvas != NULL) lv_obj_invalidate(s_type_canvas);
    }

    char in_s[16], ca_s[16], ou_s[16], leg_s[96];
    fmt_tok_k(p->input_k, in_s, sizeof(in_s));
    fmt_tok_k(p->cache_k, ca_s, sizeof(ca_s));
    fmt_tok_k(p->output_k, ou_s, sizeof(ou_s));
    snprintf(leg_s, sizeof(leg_s), "IN %s  •  CACHE %s  •  OUT %s", in_s, ca_s, ou_s);
    ui_label_set_text_if_changed(s_type_legend_lbl, valid ? leg_s : "IN --  •  CACHE --  •  OUT --");

    // 3. Top 3 模型（单行泛光点阵条）
    for (uint8_t i = 0; i < AI_MODEL_SLOTS; i++) {
        const ai_model_entry_t *m = &ai->models[i];
        char nm[36], vl[64], mt[16], mc[16];
        if (m->tok_k > 0 && m->name[0]) {
            snprintf(nm, sizeof(nm), "%u %s", (unsigned)(i + 1U), m->name);
            fmt_tok_k(m->tok_k, mt, sizeof(mt));
            fmt_usd(m->cost_cents, mc, sizeof(mc));
            snprintf(vl, sizeof(vl), "%s • %s (%u%%)", mc, mt, (unsigned)m->pct);
            const lv_color_t bc = (m->provider == AI_PROV_ANTIGRAVITY)
                                      ? (ui_theme_is_light() ? lv_color_hex(0x5B4CE6) : lv_color_hex(0x8B7CF6))
                                      : UI_COLOR_WHITE;
            update_simple_dotbar(&s_mrows[i].bar, (int32_t)m->pct, bc);
        } else {
            snprintf(nm, sizeof(nm), "%u --", (unsigned)(i + 1U));
            snprintf(vl, sizeof(vl), "--");
            update_simple_dotbar(&s_mrows[i].bar, 0, UI_COLOR_MUTED);
        }
        ui_label_set_text_if_changed(s_mrows[i].name_lbl, nm);
        ui_label_set_text_if_changed(s_mrows[i].val_lbl, vl);
    }

    // 4. 曲线与热力图
    if (memcmp(s_curve_agy, ai->curve_agy, AI_CURVE_DAYS) != 0 ||
        memcmp(s_curve_cdx, ai->curve_codex, AI_CURVE_DAYS) != 0) {
        memcpy(s_curve_agy, ai->curve_agy, AI_CURVE_DAYS);
        memcpy(s_curve_cdx, ai->curve_codex, AI_CURVE_DAYS);
        if (s_curve_canvas != NULL) lv_obj_invalidate(s_curve_canvas);
    }
    if (memcmp(s_heat, ai->heat, AI_HEAT_DAYS) != 0) {
        memcpy(s_heat, ai->heat, AI_HEAT_DAYS);
        if (s_heat_canvas != NULL) lv_obj_invalidate(s_heat_canvas);
    }
}
