#include "ui_meter.h"
#include <math.h>

static void on_ruler_draw_post(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    ui_ruler_t *st = (ui_ruler_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    const int32_t x0 = coords.x1;
    const int32_t y0 = coords.y1;
    const int32_t w = lv_area_get_width(&coords);

    const int32_t tick_h = lv_area_get_height(&coords) - 12;
    const int ticks = st->ticks;
    lv_draw_line_dsc_t ld;
    lv_draw_line_dsc_init(&ld);
    ld.opa = LV_OPA_COVER;

    for (int i = 0; i <= ticks; i++) {
        const float f = (float)i / (float)ticks;
        const int32_t tx = x0 + 2 + (int32_t)lroundf(f * (float)(w - 4));
        if (tx + 2 < layer->_clip_area.x1 || tx - 2 > layer->_clip_area.x2) continue;
        const bool is_major = (i % 10 == 0);
        const bool is_mid   = (i % 5 == 0);
        const int32_t th    = is_major ? 26 : (is_mid ? 17 : 10);
        const bool is_hot   = (f >= st->hot_from_frac);

        ld.p1.x = tx;
        ld.p1.y = y0 + tick_h - th;
        ld.p2.x = tx;
        ld.p2.y = y0 + tick_h;
        ld.width = is_major ? 2 : 1;
        ld.color = is_hot ? UI_COLOR_RED
                 : is_major ? UI_COLOR_WHITE
                 : is_mid ? UI_COLOR_MUTED
                 : UI_COLOR_RULE;
        lv_draw_line(layer, &ld);
    }

    float frac = st->frac;
    if (frac < 0.0f) frac = 0.0f;
    if (frac > 1.0f) frac = 1.0f;
    const int32_t cx = x0 + 2 + (int32_t)lroundf(frac * (float)(w - 4));
    const lv_color_t ptr_col = (frac >= st->hot_from_frac) ? UI_COLOR_RED : st->accent;

    // 刻度线下方 3px 圆角主题色进度底轨（对齐桌面 Direct2D draw_ruler）
    lv_draw_rect_dsc_t trd;
    lv_draw_rect_dsc_init(&trd);
    trd.radius = 2;
    trd.bg_opa = LV_OPA_COVER;
    trd.bg_color = UI_COLOR_TRACK;
    lv_area_t trk_bg = { x0, y0 + tick_h + 6, x0 + w - 1, y0 + tick_h + 8 };
    lv_draw_rect(layer, &trd, &trk_bg);

    trd.bg_color = ptr_col;
    trd.bg_opa = LV_OPA_90;
    const int32_t fill_x2 = (cx > x0 + 3) ? cx : (x0 + 3);
    lv_area_t trk_fg = { x0, y0 + tick_h + 6, fill_x2, y0 + tick_h + 8 };
    lv_draw_rect(layer, &trd, &trk_fg);

    lv_draw_triangle_dsc_t td;
    lv_draw_triangle_dsc_init(&td);
    td.color = ptr_col;
    td.opa = LV_OPA_COVER;
    td.p[0].x = cx - 7; td.p[0].y = y0;
    td.p[1].x = cx + 7; td.p[1].y = y0;
    td.p[2].x = cx;     td.p[2].y = y0 + 11;
    lv_draw_triangle(layer, &td);

    ld.p1.x = cx;
    ld.p1.y = y0 + 11;
    ld.p2.x = cx;
    ld.p2.y = y0 + tick_h + 9;
    ld.width = 2;
    ld.color = ptr_col;
    lv_draw_line(layer, &ld);
}

static void on_seg_draw_post(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    ui_segments_t *st = (ui_segments_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    const int32_t x0 = coords.x1;
    const int32_t y0 = coords.y1;
    const int32_t w = lv_area_get_width(&coords);

    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = 2;
    rd.bg_opa = LV_OPA_COVER;

    const int segs = st->segments;
    const int on = st->lit;
    const float pitch = (float)w / (float)segs;

    const int32_t sw = (int32_t)lroundf(pitch - 3.5f);
    for (int i = 0; i < segs; i++) {
        const int32_t sx = x0 + (int32_t)lroundf((float)i * pitch);
        lv_area_t a = { sx, y0, sx + (sw > 2 ? sw : 2) - 1, coords.y2 - 2 };
        if (a.x2 < layer->_clip_area.x1 || a.x1 > layer->_clip_area.x2) continue;
        rd.bg_color = (i < on) ? ((i >= st->accent_from) ? st->accent : UI_COLOR_WHITE) : UI_COLOR_TRACK;
        lv_draw_rect(layer, &rd, &a);
    }
}


void ui_ruler_create(lv_obj_t *parent, ui_ruler_t *st, ui_box_t box, uint8_t ticks, float hot_from)
{
    *st = (ui_ruler_t){.ticks = ticks ? ticks : 1, .width = box.w, .last_px = -1,
                       .accent = UI_COLOR_RED, .hot_from_frac = hot_from};
    st->obj = ui_canvas_create(parent, box, on_ruler_draw_post, st);
}

void ui_ruler_style(ui_ruler_t *st, lv_color_t accent, float hot_from)
{
    if (lv_color_eq(st->accent, accent) && st->hot_from_frac == hot_from) return;
    st->hot_from_frac = hot_from;
    st->accent = accent;
    lv_obj_invalidate(st->obj);
}

void ui_ruler_set(ui_ruler_t *st, float fraction)
{
    const float value = LV_CLAMP(0.0f, fraction, 1.0f);
    const int32_t x = 2 + (int32_t)lroundf(value * (float)(st->width - 4));
    const int32_t old = st->last_px;
    const bool recolor = (value >= st->hot_from_frac) != (st->frac >= st->hot_from_frac);
    st->frac = value;
    st->last_px = x;
    // 阈值跨越会让整条已填充轨道变色。其余情况只更新指针扫过的区域。
    if (old < 0 || recolor) lv_obj_invalidate(st->obj);
    else if (old != x) ui_invalidate_columns(st->obj, LV_MIN(old, x) - 9, LV_MAX(old, x) + 9);
}

void ui_segments_create(lv_obj_t *parent, ui_segments_t *st, ui_box_t box, uint8_t count, uint8_t accent_from)
{
    *st = (ui_segments_t){.segments = count ? count : 1, .accent_from = accent_from, .lit = -1};
    st->obj = ui_canvas_create(parent, box, on_seg_draw_post, st);
}

void ui_segments_set(ui_segments_t *st, float fraction, lv_color_t accent)
{
    const int lit = (int)lroundf(LV_CLAMP(0.0f, fraction, 1.0f) * st->segments);
    const int old = st->lit;
    st->lit = lit;
    if (old < 0 || !lv_color_eq(st->accent, accent)) {
        st->accent = accent;
        lv_obj_invalidate(st->obj);
    } else if (old != lit) {
        const float pitch = (float)lv_obj_get_width(st->obj) / st->segments;
        ui_invalidate_columns(st->obj, (int32_t)lroundf(LV_MIN(old, lit) * pitch),
                              (int32_t)lroundf(LV_MAX(old, lit) * pitch) + 1);
    }
}
