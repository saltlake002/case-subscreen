// -*- coding: utf-8 -*-
// Monolith v3.0 徕卡黑白红设计令牌（支持 Pure Black #000000 与 Gallery White #FFFFFF 双主题）
#pragma once

#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "lvgl.h"

// 抗锯齿高清自定义字库套件（fonts/font_monolith_*.c — Segoe UI / Bahnschrift 4bpp）
LV_FONT_DECLARE(font_monolith_144);
LV_FONT_DECLARE(font_monolith_96);
LV_FONT_DECLARE(font_monolith_44);
LV_FONT_DECLARE(font_monolith_28);
LV_FONT_DECLARE(font_monolith_24);
LV_FONT_DECLARE(font_monolith_20);
LV_FONT_DECLARE(font_monolith_16);
LV_FONT_DECLARE(font_monolith_14);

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
#define UI_ACCENT_H             2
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
