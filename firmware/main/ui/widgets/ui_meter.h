#pragma once
#include "ui_base.h"

typedef struct {
    lv_obj_t *obj;
    float frac, hot_from_frac;
    lv_color_t accent;
    int32_t width, last_px;
    uint8_t ticks;
} ui_ruler_t;

typedef struct {
    lv_obj_t *obj;
    lv_color_t accent;
    uint8_t segments, accent_from;
    int16_t lit;
} ui_segments_t;

void ui_ruler_create(lv_obj_t *parent, ui_ruler_t *st, ui_box_t box, uint8_t ticks, float hot_from);
void ui_ruler_style(ui_ruler_t *st, lv_color_t accent, float hot_from);
void ui_ruler_set(ui_ruler_t *st, float fraction);

void ui_segments_create(lv_obj_t *parent, ui_segments_t *st, ui_box_t box, uint8_t count, uint8_t accent_from);
void ui_segments_set(ui_segments_t *st, float fraction, lv_color_t accent);
