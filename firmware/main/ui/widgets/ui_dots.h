#pragma once
#include "ui_base.h"

// Caller owns the state for the lifetime of its LVGL object. Configs are copied.
typedef struct { int16_t pitch, diameter; } ui_dot_size_t;
typedef struct {
    lv_obj_t *obj;
    char text[16];
    ui_dot_size_t size;
    int32_t accent_from;
    lv_color_t accent;
} ui_dot_text_t;

typedef struct {
    uint8_t columns, rows, pitch, diameter, accent_from;
    bool split; // Two lit colours separated by the value, instead of a dim tail.
} ui_dot_bar_cfg_t;
typedef struct {
    lv_obj_t *obj;
    ui_dot_bar_cfg_t cfg;
    int32_t lit_cols;
    lv_color_t accent;
} ui_dot_bar_t;

#define UI_DOT_HIST_MAX 60
typedef struct {
    uint8_t columns, rows, pitch_x, pitch_y, diameter, accent_above;
} ui_dot_hist_cfg_t;
typedef struct {
    lv_obj_t *obj;
    ui_dot_hist_cfg_t cfg;
    int16_t cols[UI_DOT_HIST_MAX];
    lv_color_t accent;
} ui_dot_hist_t;

void ui_dot_text_create(lv_obj_t *parent, ui_dot_text_t *st, ui_box_t box, ui_dot_size_t size);
void ui_dot_text_layout(ui_dot_text_t *st, int32_t x, int32_t y, ui_dot_size_t size);
void ui_dot_text_set(ui_dot_text_t *st, const char *text, int32_t accent_from, lv_color_t accent);
void ui_dot_bar_create(lv_obj_t *parent, ui_dot_bar_t *st, ui_box_t box, ui_dot_bar_cfg_t cfg);
void ui_dot_bar_set(ui_dot_bar_t *st, float fraction, lv_color_t accent);
void ui_dot_hist_create(lv_obj_t *parent, ui_dot_hist_t *st, ui_box_t box, ui_dot_hist_cfg_t cfg);
void ui_dot_hist_set(ui_dot_hist_t *st, const int16_t *samples, int count);
void ui_dot_hist_color(ui_dot_hist_t *st, lv_color_t accent);
