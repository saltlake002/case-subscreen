// -*- coding: utf-8 -*-
// Monolith 徕卡黑白红设计令牌（零卡片极简工业仪表 · 440x1920 竖屏）
#pragma once

#include <stdbool.h>
#include <string.h>
#include "lvgl.h"

// 抗锯齿高清自定义大字库（fonts/font_monolith_*.c）
LV_FONT_DECLARE(font_monolith_144);
LV_FONT_DECLARE(font_monolith_96);
LV_FONT_DECLARE(font_monolith_44);

// 纯黑深灰表面（无圆角灰盒子，黑化玻璃下边框彻底隐身）
#define UI_COLOR_BG             lv_color_hex(0x040404)
#define UI_COLOR_BG_PURE        lv_color_hex(0x000000)
#define UI_COLOR_BG_BRAUN       lv_color_hex(0x090909)
#define UI_COLOR_BG_HUD         lv_color_hex(0x030304)

// 发丝分割线与刻度轨道
#define UI_COLOR_RULE           lv_color_hex(0x262626)
#define UI_COLOR_RULE_DIM       lv_color_hex(0x18181A)
#define UI_COLOR_TRACK          lv_color_hex(0x1C1C1E)
#define UI_COLOR_DOT_OFF        lv_color_hex(0x151515)

// 文本与单色亮度阶梯
#define UI_COLOR_WHITE          lv_color_hex(0xF5F5F3)
#define UI_COLOR_SILVER         lv_color_hex(0xA0A09E)
#define UI_COLOR_MUTED          lv_color_hex(0x666666)
#define UI_COLOR_DIM            lv_color_hex(0x444444)

// 唯一情绪强调色：徕卡信号红（仅用于焦点、游标与告警）
#define UI_COLOR_RED            lv_color_hex(0xE52521)

// 屏幕几何常数（原生竖屏 440x1920）
#define UI_SCREEN_W             440
#define UI_SCREEN_H             1920
#define UI_HEADER_H             76
#define UI_FOOTER_H             76
#define UI_CONTENT_H            (UI_SCREEN_H - UI_HEADER_H - UI_FOOTER_H) // 1768px

static inline lv_color_t ui_accent_color(uint32_t accent_rgb)
{
    return lv_color_hex(accent_rgb & 0x00FFFFFFU);
}

static inline lv_color_t ui_temp_color_thresh(float temp_c, uint8_t alert_c)
{
    return (temp_c >= (float)alert_c) ? UI_COLOR_RED : UI_COLOR_WHITE;
}

static inline lv_color_t ui_temp_color(float temp_c)
{
    return ui_temp_color_thresh(temp_c, 82U);
}

static inline lv_obj_t *ui_create_hairline(lv_obj_t *parent, int32_t x, int32_t y, int32_t w, lv_color_t color)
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

static inline lv_obj_t *ui_create_label(lv_obj_t *parent, const char *txt,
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

static inline bool ui_label_set_text_if_changed(lv_obj_t *lbl, const char *txt)
{
    const char *cur = lv_label_get_text(lbl);
    if (cur != NULL && strcmp(cur, txt) == 0) {
        return false;
    }
    lv_label_set_text(lbl, txt);
    return true;
}

static inline void ui_set_text_color_if_changed(lv_obj_t *obj, lv_color_t col)
{
    if (!lv_color_eq(lv_obj_get_style_text_color(obj, 0), col)) {
        lv_obj_set_style_text_color(obj, col, 0);
    }
}

static inline void ui_set_bg_color_if_changed(lv_obj_t *obj, lv_color_t col)
{
    if (!lv_color_eq(lv_obj_get_style_bg_color(obj, 0), col)) {
        lv_obj_set_style_bg_color(obj, col, 0);
    }
}

static inline void ui_set_bar_if_changed(lv_obj_t *bar, int32_t w, lv_color_t col)
{
    if (lv_obj_get_width(bar) != w) {
        lv_obj_set_width(bar, w);
    }
    ui_set_bg_color_if_changed(bar, col);
}

static inline lv_obj_t *ui_create_mono_scope(lv_obj_t *parent, int32_t x, int32_t y,
                                             int32_t w, int32_t h,
                                             lv_color_t trace_color,
                                             lv_chart_series_t **out_ser)
{
    lv_obj_t *chart = lv_chart_create(parent);
    lv_obj_set_pos(chart, x, y);
    lv_obj_set_size(chart, w, h);
    lv_chart_set_type(chart, LV_CHART_TYPE_LINE);
    lv_chart_set_point_count(chart, 60);
    lv_chart_set_axis_range(chart, LV_CHART_AXIS_PRIMARY_Y, 0, 100);
    lv_chart_set_div_line_count(chart, 1, 0);

    lv_obj_set_style_bg_opa(chart, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(chart, 0, 0);
    lv_obj_set_style_radius(chart, 0, 0);
    lv_obj_set_style_pad_all(chart, 2, 0);
    lv_obj_set_style_line_color(chart, UI_COLOR_RULE_DIM, LV_PART_MAIN);
    lv_obj_set_style_line_width(chart, 1, LV_PART_MAIN);
    lv_obj_set_style_line_width(chart, 2, LV_PART_ITEMS);
    lv_obj_set_style_size(chart, 0, 0, LV_PART_INDICATOR);
    lv_obj_clear_flag(chart, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    *out_ser = lv_chart_add_series(chart, trace_color, LV_CHART_AXIS_PRIMARY_Y);
    return chart;
}
