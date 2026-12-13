// -*- coding: utf-8 -*-
// Monolith v3.0 徕卡黑白红设计令牌（支持 Pure Black #000000 与 Gallery White #FFFFFF 双主题）
#pragma once

#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include "lvgl.h"

// 抗锯齿高清自定义大字库（fonts/font_monolith_*.c）
LV_FONT_DECLARE(font_monolith_144);
LV_FONT_DECLARE(font_monolith_96);
LV_FONT_DECLARE(font_monolith_44);

typedef struct {
    uint32_t bg;
    uint32_t surface;
    uint32_t surface_hi;
    uint32_t rule;
    uint32_t rule_dim;
    uint32_t track;
    uint32_t dot_off;
    uint32_t ink;
    uint32_t silver;
    uint32_t muted;
    uint32_t dim;
} ui_palette_t;

void ui_theme_set_light(bool light);
bool ui_theme_is_light(void);
const ui_palette_t *ui_theme_palette(void);

// 动态双主题令牌（Dark=#000000 纯黑防泛白 · Light=#FFFFFF 美术馆纸白，含双阶工业面板材质层次）
#define UI_COLOR_BG             lv_color_hex(ui_theme_palette()->bg)
#define UI_COLOR_SURFACE        lv_color_hex(ui_theme_palette()->surface)
#define UI_COLOR_SURFACE_HI     lv_color_hex(ui_theme_palette()->surface_hi)
#define UI_COLOR_BG_PURE        lv_color_hex(ui_theme_palette()->bg)
#define UI_COLOR_BG_BRAUN       lv_color_hex(ui_theme_palette()->bg)
#define UI_COLOR_BG_HUD         lv_color_hex(ui_theme_palette()->bg)

#define UI_COLOR_RULE           lv_color_hex(ui_theme_palette()->rule)
#define UI_COLOR_RULE_DIM       lv_color_hex(ui_theme_palette()->rule_dim)
#define UI_COLOR_TRACK          lv_color_hex(ui_theme_palette()->track)
#define UI_COLOR_DOT_OFF        lv_color_hex(ui_theme_palette()->dot_off)

// 主墨色 / 阶梯灰（暗底为纯白/银灰，白底为深碳黑/石板灰）
#define UI_COLOR_WHITE          lv_color_hex(ui_theme_palette()->ink)
#define UI_COLOR_SILVER         lv_color_hex(ui_theme_palette()->silver)
#define UI_COLOR_MUTED          lv_color_hex(ui_theme_palette()->muted)
#define UI_COLOR_DIM            lv_color_hex(ui_theme_palette()->dim)
#define UI_COLOR_KNOB_WHITE     lv_color_hex(0xFFFFFF)

// 唯一情绪强调色：徕卡信号红（仅用于焦点、游标与告警）
#define UI_COLOR_RED            lv_color_hex(0xE52521)

// 屏幕几何常数（原生竖屏 440x1920 · Monolith v3.0 全屏无顶栏）
#define UI_SCREEN_W             440
#define UI_SCREEN_H             1920
#define UI_HEADER_H             0
#define UI_FOOTER_H             76
#define UI_CONTENT_H            (UI_SCREEN_H - UI_HEADER_H - UI_FOOTER_H) // 1844px

static inline lv_color_t ui_accent_color(uint32_t accent_rgb)
{
    uint32_t rgb = accent_rgb & 0x00FFFFFFU;
    if (ui_theme_is_light()) {
        const uint32_t r = (rgb >> 16) & 0xFFU;
        const uint32_t g = (rgb >> 8) & 0xFFU;
        const uint32_t b = rgb & 0xFFU;
        // 钛白信号色在纯白底上自动转深碳黑，确保对比度；其余亮色微压深一层更耐看
        if (r * 299U + g * 587U + b * 114U > 200000U) {
            return lv_color_hex(0x141416);
        }
        if (rgb == 0xF59E0BU) return lv_color_hex(0xD97706);
        if (rgb == 0x38BDF8U) return lv_color_hex(0x0284C7);
        if (rgb == 0x22C55EU) return lv_color_hex(0x16A34A);
    }
    return lv_color_hex(rgb);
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
