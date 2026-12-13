// -*- coding: utf-8 -*-
// Monolith 高质感示波器组件：Catmull-Rom 平滑曲线 + LVGL 9 垂直透明渐变面积填充 + 虚线参考网格 + 末端双层发光圆点
#pragma once

#include <stdint.h>
#include "ui_base.h"

#ifdef __cplusplus
extern "C" {
#endif

#define UI_SCOPE_MAX_PTS 60

typedef struct {
    uint8_t line_width;
    uint8_t fill_step; // 0 disables gradient fill
    uint8_t halo_radius;
    uint8_t fill_opacity;
} ui_scope_style_t;

typedef struct {
    lv_obj_t *obj;
    ui_scope_style_t style;
    int16_t values[UI_SCOPE_MAX_PTS]; // 0..100，负值表示无效/未采样
    lv_color_t color;
} ui_scope_t;

ui_scope_style_t ui_scope_default_style(void);
void ui_scope_create(lv_obj_t *parent, ui_scope_t *sc, ui_box_t box,
                     lv_color_t trace_color, ui_scope_style_t style);

void ui_scope_set_color(ui_scope_t *sc, lv_color_t trace_color);

void ui_scope_set_values(ui_scope_t *sc, const int16_t *vals, int count);

#ifdef __cplusplus
}
#endif
