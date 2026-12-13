#pragma once
#include "ui/ui_theme.h"

// Coordinates are relative to the page. Widgets store dimensions once at creation.
typedef struct { int32_t x, y, w, h; } ui_box_t;
typedef struct { lv_obj_t *fill; int32_t width, height, last_px; } ui_capsule_t;

lv_obj_t *ui_canvas_create(lv_obj_t *parent, ui_box_t box, lv_event_cb_t draw, void *state);
void ui_invalidate_columns(lv_obj_t *obj, int32_t first_px, int32_t last_px);
ui_capsule_t ui_create_capsule_bar(lv_obj_t *parent, int32_t x, int32_t y, int32_t w, int32_t h, lv_color_t color);
void ui_set_capsule_bar(ui_capsule_t *bar, float pct, lv_color_t color);

lv_obj_t *ui_create_hairline(lv_obj_t *parent, int32_t x, int32_t y, int32_t w, lv_color_t color);
lv_obj_t *ui_create_label(lv_obj_t *parent, const char *txt, const lv_font_t *font, lv_color_t color, int32_t letter_sp);
bool ui_label_set_text_if_changed(lv_obj_t *lbl, const char *txt);
void ui_set_text_color_if_changed(lv_obj_t *obj, lv_color_t col);
void ui_set_bg_color_if_changed(lv_obj_t *obj, lv_color_t col);
void ui_set_border_color_if_changed(lv_obj_t *obj, lv_color_t col);
void ui_set_bar_if_changed(lv_obj_t *bar, int32_t w, lv_color_t col);
lv_obj_t *ui_create_vline(lv_obj_t *parent, int32_t x, int32_t y, int32_t h, lv_color_t color);
lv_obj_t *ui_create_dotted_rule(lv_obj_t *parent, int32_t x, int32_t y, int32_t w);
lv_obj_t *ui_create_card(lv_obj_t *parent, int32_t x, int32_t y, int32_t w, int32_t h);
