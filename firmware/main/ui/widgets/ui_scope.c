// -*- coding: utf-8 -*-
// Monolith 高质感示波器组件：Catmull-Rom 平滑曲线 + LVGL 9 垂直线性透明渐变填充 + 虚线参考网 + 末端双层发光点

#include "ui_scope.h"

#include <math.h>
#include <string.h>

static float clampf_s(float v, float lo, float hi)
{
    if (v < lo) return lo;
    if (v > hi) return hi;
    return v;
}

static float catmull_rom(float p0, float p1, float p2, float p3, float t)
{
    const float t2 = t * t;
    const float t3 = t2 * t;
    return 0.5f * ((2.0f * p1) +
                   (-p0 + p2) * t +
                   (2.0f * p0 - 5.0f * p1 + 4.0f * p2 - p3) * t2 +
                   (-p0 + 3.0f * p1 - 3.0f * p2 + p3) * t3);
}

static void on_scope_draw_post(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    ui_scope_t *sc = (ui_scope_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);
    if (sc == NULL) return;

    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    const int32_t x0 = coords.x1;
    const int32_t y0 = coords.y1;
    const int32_t w = lv_area_get_width(&coords);
    const int32_t h = lv_area_get_height(&coords);
    if (w < 16 || h < 16) return;

    // 1. 3 条水平参考网格（25%/75% 细虚线，50% 实细线）+ 底部基线
    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = 0;
    rd.bg_opa = LV_OPA_COVER;
    rd.bg_color = UI_COLOR_RULE_DIM;

    for (int i = 1; i <= 3; i++) {
        const int32_t gy = y0 + (h * i) / 4;
        if (gy < layer->_clip_area.y1 || gy > layer->_clip_area.y2) continue;
        if (i == 2) {
            lv_area_t a = { x0, gy, x0 + w - 1, gy };
            lv_draw_rect(layer, &rd, &a);
        } else {
            for (int32_t gx = x0; gx < x0 + w; gx += 7) {
                if (gx + 1 < layer->_clip_area.x1 || gx > layer->_clip_area.x2) continue;
                lv_area_t a = { gx, gy, (gx + 1 < x0 + w) ? (gx + 1) : (x0 + w - 1), gy };
                lv_draw_rect(layer, &rd, &a);
            }
        }
    }
    rd.bg_color = UI_COLOR_RULE;
    lv_area_t base_a = { x0, y0 + h - 1, x0 + w - 1, y0 + h - 1 };
    lv_draw_rect(layer, &rd, &base_a);

    // 2. 收集有效采样点（跳过负值无效位）
    float px[UI_SCOPE_MAX_PTS];
    float py[UI_SCOPE_MAX_PTS];
    int n = 0;
    const float top = (float)y0 + 10.0f;
    const float bot = (float)(y0 + h - 2);
    const float span_y = bot - top;
    const float pw = (float)(w - 10);

    for (int i = 0; i < UI_SCOPE_MAX_PTS; i++) {
        if (sc->values[i] < 0) continue;
        const float v = clampf_s((float)sc->values[i], 0.0f, 100.0f);
        px[n] = (float)x0 + ((float)i / (float)(UI_SCOPE_MAX_PTS - 1)) * pw;
        py[n] = bot - (v / 100.0f) * span_y;
        n++;
    }
    if (n < 2) return;

    // 3. 逐列绘制 Catmull-Rom 曲线下的垂直线性透明渐变填充（与 Direct2D LinearGradientBrush 等价）
    const float base_opa = sc->style.fill_opacity;
    const int32_t step_x = sc->style.fill_step;
    const int32_t start_x = (int32_t)lroundf(px[0]);
    const int32_t end_x = (int32_t)lroundf(px[n - 1]);

    lv_draw_rect_dsc_t gd;
    lv_draw_rect_dsc_init(&gd);
    gd.radius = 0;
    gd.bg_opa = LV_OPA_COVER;
    gd.bg_grad.dir = LV_GRAD_DIR_VER;
    gd.bg_grad.stops_count = 2;
    gd.bg_grad.stops[0].color = sc->color;
    gd.bg_grad.stops[0].frac = 0;
    gd.bg_grad.stops[1].color = sc->color;
    gd.bg_grad.stops[1].opa = LV_OPA_TRANSP;
    gd.bg_grad.stops[1].frac = 255;

    int seg = 0;
    for (int32_t sx = start_x; step_x > 0 && sx <= end_x; sx += step_x) {
        if (sx + step_x <= layer->_clip_area.x1) continue;
        if (sx > layer->_clip_area.x2) break;
        const float fx = (float)sx;
        while (seg < n - 2 && px[seg + 1] < fx) {
            seg++;
        }
        const float dx = px[seg + 1] - px[seg];
        const float t = (dx > 0.001f) ? clampf_s((fx - px[seg]) / dx, 0.0f, 1.0f) : 0.0f;
        const float y_m1 = py[seg > 0 ? seg - 1 : 0];
        const float y_0  = py[seg];
        const float y_1  = py[seg + 1];
        const float y_2  = py[(seg + 2 < n) ? (seg + 2) : (n - 1)];
        const float cy = clampf_s(catmull_rom(y_m1, y_0, y_1, y_2, t), top, bot);
        const int32_t iy = (int32_t)lroundf(cy);
        const int32_t ibot = (int32_t)bot;
        if (iy < ibot) {
            const float rel_h = clampf_s((bot - cy) / span_y, 0.0f, 1.0f);
            const uint8_t top_opa = (uint8_t)lroundf(base_opa * rel_h);
            if (top_opa >= 3) {
                gd.bg_grad.stops[0].opa = top_opa;
                const int32_t sx2 = (sx + step_x - 1 <= end_x) ? (sx + step_x - 1) : end_x;
                lv_area_t fa = { sx, iy, sx2, ibot };
                lv_draw_rect(layer, &gd, &fa);
            }
        }
    }

    // 4. 2px 抗锯齿平滑曲线主描边（每段 2 阶细分，消除折线棱角）
    lv_draw_line_dsc_t ld;
    lv_draw_line_dsc_init(&ld);
    ld.color = sc->color;
    ld.width = sc->style.line_width;
    ld.opa = LV_OPA_COVER;
    ld.round_start = 1;
    ld.round_end = 1;

    for (int i = 0; i < n - 1; i++) {
        if (px[i + 1] + ld.width + 1 < layer->_clip_area.x1) continue;
        if (px[i] - ld.width - 1 > layer->_clip_area.x2) break;
        const float y_m1 = py[i > 0 ? i - 1 : 0];
        const float y_0  = py[i];
        const float y_1  = py[i + 1];
        const float y_2  = py[(i + 2 < n) ? (i + 2) : (n - 1)];
        const float xm = 0.5f * (px[i] + px[i + 1]);
        const float ym = clampf_s(catmull_rom(y_m1, y_0, y_1, y_2, 0.5f), top, bot);

        ld.p1.x = px[i];  ld.p1.y = y_0;
        ld.p2.x = xm;     ld.p2.y = ym;
        lv_draw_line(layer, &ld);

        ld.p1.x = xm;        ld.p1.y = ym;
        ld.p2.x = px[i + 1]; ld.p2.y = y_1;
        lv_draw_line(layer, &ld);
    }

    // 5. 末端双层发光实时圆点（r=8 柔和外光晕 + r=3.5 亮核）
    const int32_t lx = (int32_t)lroundf(px[n - 1]);
    const int32_t ly = (int32_t)lroundf(py[n - 1]);
    lv_draw_rect_dsc_t dot;
    lv_draw_rect_dsc_init(&dot);
    dot.radius = LV_RADIUS_CIRCLE;
    dot.bg_color = sc->color;

    dot.bg_opa = LV_OPA_20;
    const int32_t r = sc->style.halo_radius;
    lv_area_t halo = { lx - r, ly - r, lx + r, ly + r };
    if (r) lv_draw_rect(layer, &dot, &halo);

    dot.bg_opa = LV_OPA_COVER;
    lv_area_t core = { lx - 3, ly - 3, lx + 4, ly + 4 };
    lv_draw_rect(layer, &dot, &core);
}

ui_scope_style_t ui_scope_default_style(void)
{
    return (ui_scope_style_t){.line_width = 2, .fill_step = 3, .halo_radius = 8,
                              .fill_opacity = ui_theme_is_light() ? 52 : 78};
}

void ui_scope_create(lv_obj_t *parent, ui_scope_t *sc, ui_box_t box,
                     lv_color_t trace_color, ui_scope_style_t style)
{
    memset(sc, 0, sizeof(*sc));
    for (int i = 0; i < UI_SCOPE_MAX_PTS; i++) {
        sc->values[i] = -1;
    }
    sc->color = trace_color;
    sc->style = style;
    sc->obj = ui_canvas_create(parent, box, on_scope_draw_post, sc);
}

void ui_scope_set_color(ui_scope_t *sc, lv_color_t trace_color)
{
    if (sc == NULL || sc->obj == NULL) return;
    if (!lv_color_eq(sc->color, trace_color)) {
        sc->color = trace_color;
        lv_obj_invalidate(sc->obj);
    }
}

void ui_scope_set_values(ui_scope_t *sc, const int16_t *vals, int count)
{
    if (sc == NULL || sc->obj == NULL || vals == NULL) return;
    int first = UI_SCOPE_MAX_PTS, last = -1;
    bool gap = false;
    for (int i = 0; i < UI_SCOPE_MAX_PTS; i++) {
        const int16_t v = i < count ? vals[i] : -1;
        gap |= v < 0 || sc->values[i] < 0;
        if (sc->values[i] == v) continue;
        sc->values[i] = v;
        if (i < first) first = i;
        last = i;
    }
    if (last < 0) return;

    // A Catmull-Rom sample influences two spans on each side. Missing samples
    // change the neighbours of a segment, so use the whole chart in that case.
    if (gap || (first <= 2 && last >= UI_SCOPE_MAX_PTS - 3)) {
        lv_obj_invalidate(sc->obj);
        return;
    }
    const float pitch = (float)(lv_obj_get_width(sc->obj) - 10) / (UI_SCOPE_MAX_PTS - 1);
    const int32_t margin = 2 + LV_MAX(4, LV_MAX(sc->style.halo_radius,
                                  LV_MAX(sc->style.line_width, sc->style.fill_step)));
    ui_invalidate_columns(sc->obj, (int32_t)((first - 2) * pitch) - margin,
                          (int32_t)((last + 2) * pitch) + margin);
}
