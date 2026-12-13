#include "ui_base.h"

lv_obj_t *ui_canvas_create(lv_obj_t *parent, ui_box_t box, lv_event_cb_t cb, void *user_data)
{
    lv_obj_t *obj = lv_obj_create(parent);
    lv_obj_set_pos(obj, box.x, box.y);
    lv_obj_set_size(obj, box.w, box.h);
    lv_obj_set_style_bg_opa(obj, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(obj, 0, 0);
    lv_obj_set_style_radius(obj, 0, 0);
    lv_obj_set_style_pad_all(obj, 0, 0);
    lv_obj_clear_flag(obj, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(obj, cb, LV_EVENT_DRAW_POST, user_data);
    return obj;
}

// 局部坐标转屏幕坐标。布局尚未完成时保留完整失效，避免首次创建漏画。
void ui_invalidate_columns(lv_obj_t *obj, int32_t first_px, int32_t last_px)
{
    lv_area_t a;
    lv_obj_get_coords(obj, &a);
    if (lv_area_get_width(&a) <= 0 || lv_area_get_height(&a) <= 0) {
        lv_obj_invalidate(obj);
        return;
    }
    a.x2 = LV_MIN(a.x2, a.x1 + last_px);
    a.x1 += LV_MAX(0, first_px);
    if (a.x1 <= a.x2) lv_obj_invalidate_area(obj, &a);
}

lv_obj_t *ui_create_hairline(lv_obj_t *parent, int32_t x, int32_t y, int32_t w, lv_color_t color)
{
    lv_obj_t *line = lv_obj_create(parent);
    lv_obj_set_pos(line, x, y);
    lv_obj_set_size(line, w, 1);
    lv_obj_set_style_bg_color(line, color, 0);
    lv_obj_set_style_bg_opa(line, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(line, 0, 0);
    lv_obj_set_style_radius(line, 0, 0);
    lv_obj_set_style_pad_all(line, 0, 0);
    lv_obj_clear_flag(line, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    return line;
}

lv_obj_t *ui_create_label(lv_obj_t *parent, const char *txt,
                                        const lv_font_t *font, lv_color_t color,
                                        int32_t letter_sp)
{
    lv_obj_t *lbl = lv_label_create(parent);
    lv_label_set_text(lbl, txt);
    lv_obj_set_style_text_font(lbl, font, 0);
    lv_obj_set_style_text_color(lbl, color, 0);
    if (letter_sp > 0) {
        lv_obj_set_style_text_letter_space(lbl, letter_sp, 0);
    }
    return lbl;
}

bool ui_label_set_text_if_changed(lv_obj_t *lbl, const char *txt)
{
    const char *cur = lv_label_get_text(lbl);
    if (cur != NULL && strcmp(cur, txt) == 0) {
        return false;
    }
    lv_label_set_text(lbl, txt);
    return true;
}

void ui_set_text_color_if_changed(lv_obj_t *obj, lv_color_t col)
{
    if (!lv_color_eq(lv_obj_get_style_text_color(obj, 0), col)) {
        lv_obj_set_style_text_color(obj, col, 0);
    }
}

void ui_set_bg_color_if_changed(lv_obj_t *obj, lv_color_t col)
{
    if (!lv_color_eq(lv_obj_get_style_bg_color(obj, 0), col)) {
        lv_obj_set_style_bg_color(obj, col, 0);
    }
}

void ui_set_border_color_if_changed(lv_obj_t *obj, lv_color_t col)
{
    if (!lv_color_eq(lv_obj_get_style_border_color(obj, 0), col)) {
        lv_obj_set_style_border_color(obj, col, 0);
    }
}

void ui_set_bar_if_changed(lv_obj_t *bar, int32_t w, lv_color_t col)
{
    if (lv_obj_get_width(bar) != w) {
        lv_obj_set_width(bar, w);
    }
    ui_set_bg_color_if_changed(bar, col);
}

lv_obj_t *ui_create_vline(lv_obj_t *parent, int32_t x, int32_t y, int32_t h, lv_color_t color)
{
    lv_obj_t *line = lv_obj_create(parent);
    lv_obj_set_pos(line, x, y);
    lv_obj_set_size(line, 1, h);
    lv_obj_set_style_bg_color(line, color, 0);
    lv_obj_set_style_bg_opa(line, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(line, 0, 0);
    lv_obj_set_style_radius(line, 0, 0);
    lv_obj_set_style_pad_all(line, 0, 0);
    lv_obj_clear_flag(line, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    return line;
}

static void ui_dotted_rule_draw_cb(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    lv_layer_t *layer = lv_event_get_layer(e);
    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = LV_RADIUS_CIRCLE;
    rd.bg_opa = LV_OPA_COVER;
    rd.bg_color = UI_COLOR_RULE;
    for (int32_t dx = coords.x1 + 1; dx < coords.x2 - 1; dx += 8) {
        lv_area_t a = { dx, coords.y1, dx + 2, coords.y1 + 2 };
        lv_draw_rect(layer, &rd, &a);
    }
}

lv_obj_t *ui_create_dotted_rule(lv_obj_t *parent, int32_t x, int32_t y, int32_t w)
{
    lv_obj_t *obj = lv_obj_create(parent);
    lv_obj_set_pos(obj, x, y);
    lv_obj_set_size(obj, w, 3);
    lv_obj_set_style_bg_opa(obj, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(obj, 0, 0);
    lv_obj_set_style_radius(obj, 0, 0);
    lv_obj_set_style_pad_all(obj, 0, 0);
    lv_obj_clear_flag(obj, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(obj, ui_dotted_rule_draw_cb, LV_EVENT_DRAW_POST, NULL);
    return obj;
}

lv_obj_t *ui_create_card(lv_obj_t *parent, int32_t x, int32_t y, int32_t w, int32_t h)
{
    const int32_t card_r = 22;
    lv_obj_t *card = lv_obj_create(parent);
    lv_obj_set_pos(card, x, y);
    lv_obj_set_size(card, w, h);
    lv_obj_set_style_bg_color(card, UI_COLOR_SURFACE, 0);
    lv_obj_set_style_bg_opa(card, LV_OPA_COVER, 0);
    lv_obj_set_style_border_color(card, UI_COLOR_RULE, 0);
    lv_obj_set_style_border_width(card, 1, 0);
    lv_obj_set_style_radius(card, card_r, 0);
    lv_obj_set_style_pad_all(card, 0, 0);
    lv_obj_clear_flag(card, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    // 顶部 1px CNC 铝镁合金倒角微高光条（对齐桌面 Direct2D COL_CARD_SHEEN）
    if (!ui_theme_is_light() && w > card_r * 2 + 8) {
        lv_obj_t *sheen = lv_obj_create(card);
        lv_obj_set_pos(sheen, card_r, 0);
        lv_obj_set_size(sheen, w - card_r * 2, 1);
        lv_obj_set_style_bg_color(sheen, lv_color_hex(0xFFFFFF), 0);
        lv_obj_set_style_bg_opa(sheen, LV_OPA_10, 0);
        lv_obj_set_style_border_width(sheen, 0, 0);
        lv_obj_set_style_radius(sheen, 0, 0);
        lv_obj_set_style_pad_all(sheen, 0, 0);
        lv_obj_clear_flag(sheen, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    }
    return card;
}

ui_capsule_t ui_create_capsule_bar(lv_obj_t *parent, int32_t x, int32_t y,
                                              int32_t w, int32_t h, lv_color_t color)
{
    const int32_t r = h / 2;
    lv_obj_t *trk = lv_obj_create(parent);
    lv_obj_set_pos(trk, x, y);
    lv_obj_set_size(trk, w, h);
    lv_obj_set_style_bg_color(trk, UI_COLOR_TRACK, 0);
    lv_obj_set_style_bg_opa(trk, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(trk, 0, 0);
    lv_obj_set_style_radius(trk, r, 0);
    lv_obj_set_style_pad_all(trk, 0, 0);
    lv_obj_clear_flag(trk, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *fill = lv_obj_create(trk);
    lv_obj_set_pos(fill, 0, 0);
    lv_obj_set_size(fill, 0, h);
    lv_obj_set_style_bg_color(fill, color, 0);
    lv_obj_set_style_bg_opa(fill, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(fill, 0, 0);
    lv_obj_set_style_radius(fill, r, 0);
    lv_obj_set_style_pad_all(fill, 0, 0);
    lv_obj_clear_flag(fill, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    return (ui_capsule_t){fill, w, h, 0};
}

void ui_set_capsule_bar(ui_capsule_t *bar, float pct, lv_color_t color)
{
    const int32_t max_w = bar->width, h = bar->height;
    if (pct < 0.0f) pct = 0.0f;
    if (pct > 100.0f) pct = 100.0f;
    int32_t w = (int32_t)((pct / 100.0f) * (float)max_w + 0.5f);
    if (pct > 0.5f && w < h) w = h;
    if (w > max_w) w = max_w;
    if (w != bar->last_px) {
        lv_obj_set_width(bar->fill, w);
        bar->last_px = w;
    }
    ui_set_bg_color_if_changed(bar->fill, color);
}
