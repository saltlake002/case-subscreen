// -*- coding: utf-8 -*-
// 表盘 01「SWISS / 瑞士印刷 · 徕卡极简」
// 零卡片 · 1px 发丝线 · 144px 极细巨型数字 · 单色极简波形

#include "face_swiss.h"
#include "ui_theme.h"

#include <math.h>
#include <stdio.h>

#define SWISS_MX      32
#define SWISS_INNER_W (UI_SCREEN_W - SWISS_MX * 2) // 376px

typedef struct {
    // Hero (FPS 或 待机整机功耗)
    lv_obj_t *hero_kicker;
    lv_obj_t *hero_src;
    lv_obj_t *hero_val;
    lv_obj_t *hero_unit;
    lv_obj_t *hero_sub;
    lv_obj_t *hero_bar;
    lv_obj_t *hero_mid_tick;
    lv_obj_t *hero_max_tick;

    // 01 CPU
    lv_obj_t *cpu_chip;
    lv_obj_t *cpu_temp;
    lv_obj_t *cpu_deg;
    lv_obj_t *cpu_load_lbl;
    lv_obj_t *cpu_clk_lbl;
    lv_obj_t *cpu_pwr_lbl;
    lv_obj_t *cpu_bar;
    lv_obj_t *cpu_bar_mid;
    lv_obj_t *cpu_chart;
    lv_chart_series_t *cpu_ser;

    // 02 GPU
    lv_obj_t *gpu_chip;
    lv_obj_t *gpu_temp;
    lv_obj_t *gpu_deg;
    lv_obj_t *gpu_load_lbl;
    lv_obj_t *gpu_clk_lbl;
    lv_obj_t *gpu_pwr_lbl;
    lv_obj_t *gpu_bar;
    lv_obj_t *gpu_bar_mid;
    lv_obj_t *gpu_chart;
    lv_chart_series_t *gpu_ser;

    // 03 Memory + Total Power
    lv_obj_t *ram_pct;
    lv_obj_t *ram_sub;
    lv_obj_t *ram_bar;
    lv_obj_t *vram_pct;
    lv_obj_t *vram_sub;
    lv_obj_t *vram_bar;
    lv_obj_t *total_pwr;

    uint32_t last_hist_ver;
    uint32_t last_cfg_ver;
} swiss_ui_t;

static swiss_ui_t s_ui = {0};

static lv_obj_t *create_rule_fill(lv_obj_t *parent, int32_t x, int32_t y, int32_t max_w, lv_color_t color)
{
    ui_create_hairline(parent, x, y + 2, max_w, UI_COLOR_RULE);

    lv_obj_t *fill = lv_obj_create(parent);
    lv_obj_set_pos(fill, x, y);
    lv_obj_set_size(fill, 0, 3);
    lv_obj_set_style_bg_color(fill, color, 0);
    lv_obj_set_style_bg_opa(fill, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(fill, 0, 0);
    lv_obj_set_style_radius(fill, 0, 0);
    lv_obj_set_style_pad_all(fill, 0, 0);
    lv_obj_clear_flag(fill, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    return fill;
}

static void set_rule_fill(lv_obj_t *bar, int32_t max_w, float pct, lv_color_t color)
{
    if (pct < 0.0f) pct = 0.0f;
    if (pct > 100.0f) pct = 100.0f;
    int32_t w = (int32_t)lroundf((pct / 100.0f) * (float)max_w);
    if (w < 2 && pct > 0.5f) w = 2;
    ui_set_bar_if_changed(bar, w, color);
}

void face_swiss_create(lv_obj_t *parent)
{
    lv_obj_set_style_bg_color(parent, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(parent, LV_OPA_COVER, 0);
    lv_obj_set_style_pad_all(parent, 0, 0);
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLLABLE);

    // ======================== HERO (y: 30 .. 374) ========================
    s_ui.hero_kicker = ui_create_label(parent, "FRAME RATE", &lv_font_montserrat_14, UI_COLOR_MUTED, 4);
    lv_obj_set_pos(s_ui.hero_kicker, SWISS_MX, 32);

    s_ui.hero_src = ui_create_label(parent, "ETW", &lv_font_montserrat_14, UI_COLOR_DIM, 3);
    lv_obj_align(s_ui.hero_src, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 32);

    s_ui.hero_val = ui_create_label(parent, "148", &font_monolith_144, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.hero_val, -4, 0);
    lv_obj_set_pos(s_ui.hero_val, SWISS_MX - 4, 72);

    s_ui.hero_unit = ui_create_label(parent, "FPS", &lv_font_montserrat_20, UI_COLOR_RED, 5);
    lv_obj_set_pos(s_ui.hero_unit, SWISS_MX, 224);

    s_ui.hero_sub = ui_create_label(parent, "1% LOW  118", &lv_font_montserrat_20, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.hero_sub, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 224);

    s_ui.hero_bar = create_rule_fill(parent, SWISS_MX, 286, SWISS_INNER_W, UI_COLOR_RED);

    lv_obj_t *h0 = ui_create_label(parent, "0", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_set_pos(h0, SWISS_MX, 302);
    s_ui.hero_mid_tick = ui_create_label(parent, "120", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_align(s_ui.hero_mid_tick, LV_ALIGN_TOP_MID, 0, 302);
    s_ui.hero_max_tick = ui_create_label(parent, "240", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_align(s_ui.hero_max_tick, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 302);

    ui_create_hairline(parent, SWISS_MX, 356, SWISS_INNER_W, UI_COLOR_RULE);

    // ======================== 01 CPU (y: 386 .. 852) ========================
    lv_obj_t *c_idx = ui_create_label(parent, "01", &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(c_idx, SWISS_MX, 388);
    lv_obj_t *c_tit = ui_create_label(parent, "CPU", &lv_font_montserrat_16, UI_COLOR_WHITE, 4);
    lv_obj_set_pos(c_tit, SWISS_MX + 34, 386);
    s_ui.cpu_chip = ui_create_label(parent, "9850X3D", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_align(s_ui.cpu_chip, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 388);

    s_ui.cpu_temp = ui_create_label(parent, "58", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.cpu_temp, -3, 0);
    lv_obj_set_pos(s_ui.cpu_temp, SWISS_MX - 2, 446);

    s_ui.cpu_deg = ui_create_label(parent, "°C", &lv_font_montserrat_24, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.cpu_deg, s_ui.cpu_temp, LV_ALIGN_OUT_RIGHT_TOP, 6, 6);

    s_ui.cpu_load_lbl = ui_create_label(parent, "LOAD  44%", &lv_font_montserrat_20, UI_COLOR_WHITE, 1);
    lv_obj_align(s_ui.cpu_load_lbl, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 444);

    s_ui.cpu_clk_lbl = ui_create_label(parent, "CLK  5.18G", &lv_font_montserrat_20, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.cpu_clk_lbl, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 480);

    s_ui.cpu_pwr_lbl = ui_create_label(parent, "PWR   64W", &lv_font_montserrat_20, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.cpu_pwr_lbl, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 516);

    s_ui.cpu_bar = create_rule_fill(parent, SWISS_MX, 588, SWISS_INNER_W, UI_COLOR_WHITE);

    lv_obj_t *cm0 = ui_create_label(parent, "0", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_set_pos(cm0, SWISS_MX, 604);
    s_ui.cpu_bar_mid = ui_create_label(parent, "LOAD 44%", &lv_font_montserrat_14, UI_COLOR_MUTED, 2);
    lv_obj_align(s_ui.cpu_bar_mid, LV_ALIGN_TOP_MID, 0, 604);
    lv_obj_t *cm1 = ui_create_label(parent, "100", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_align(cm1, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 604);

    s_ui.cpu_chart = ui_create_mono_scope(parent, SWISS_MX, 650, SWISS_INNER_W, 152,
                                          UI_COLOR_WHITE, &s_ui.cpu_ser);

    ui_create_hairline(parent, SWISS_MX, 834, SWISS_INNER_W, UI_COLOR_RULE);

    // ======================== 02 GPU (y: 864 .. 1330) ========================
    lv_obj_t *g_idx = ui_create_label(parent, "02", &lv_font_montserrat_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(g_idx, SWISS_MX, 866);
    lv_obj_t *g_tit = ui_create_label(parent, "GPU", &lv_font_montserrat_16, UI_COLOR_WHITE, 4);
    lv_obj_set_pos(g_tit, SWISS_MX + 34, 864);
    s_ui.gpu_chip = ui_create_label(parent, "RX 7800 XT", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_align(s_ui.gpu_chip, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 866);

    s_ui.gpu_temp = ui_create_label(parent, "66", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.gpu_temp, -3, 0);
    lv_obj_set_pos(s_ui.gpu_temp, SWISS_MX - 2, 924);

    s_ui.gpu_deg = ui_create_label(parent, "°C", &lv_font_montserrat_24, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.gpu_deg, s_ui.gpu_temp, LV_ALIGN_OUT_RIGHT_TOP, 6, 6);

    s_ui.gpu_load_lbl = ui_create_label(parent, "LOAD  80%", &lv_font_montserrat_20, UI_COLOR_WHITE, 1);
    lv_obj_align(s_ui.gpu_load_lbl, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 922);

    s_ui.gpu_clk_lbl = ui_create_label(parent, "CLK  2610M", &lv_font_montserrat_20, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.gpu_clk_lbl, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 958);

    s_ui.gpu_pwr_lbl = ui_create_label(parent, "PWR  215W", &lv_font_montserrat_20, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.gpu_pwr_lbl, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 994);

    s_ui.gpu_bar = create_rule_fill(parent, SWISS_MX, 1066, SWISS_INNER_W, UI_COLOR_RED);

    lv_obj_t *gm0 = ui_create_label(parent, "0", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_set_pos(gm0, SWISS_MX, 1082);
    s_ui.gpu_bar_mid = ui_create_label(parent, "LOAD 80%", &lv_font_montserrat_14, UI_COLOR_MUTED, 2);
    lv_obj_align(s_ui.gpu_bar_mid, LV_ALIGN_TOP_MID, 0, 1082);
    lv_obj_t *gm1 = ui_create_label(parent, "100", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_align(gm1, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 1082);

    s_ui.gpu_chart = ui_create_mono_scope(parent, SWISS_MX, 1128, SWISS_INNER_W, 152,
                                          UI_COLOR_RED, &s_ui.gpu_ser);

    ui_create_hairline(parent, SWISS_MX, 1312, SWISS_INNER_W, UI_COLOR_RULE);

    // ======================== 03 MEMORY TWIN (y: 1348 .. 1730) ========================
    const int32_t col_w = 172;
    const int32_t right_x = UI_SCREEN_W - SWISS_MX - col_w;

    lv_obj_t *ram_k = ui_create_label(parent, "RAM", &lv_font_montserrat_14, UI_COLOR_MUTED, 4);
    lv_obj_set_pos(ram_k, SWISS_MX, 1352);
    s_ui.ram_pct = ui_create_label(parent, "51%", &font_monolith_44, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_ui.ram_pct, SWISS_MX, 1392);
    s_ui.ram_sub = ui_create_label(parent, "16.4 / 32 GB", &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_set_pos(s_ui.ram_sub, SWISS_MX, 1460);
    s_ui.ram_bar = create_rule_fill(parent, SWISS_MX, 1502, col_w, UI_COLOR_WHITE);

    // 竖向极细中轴线
    lv_obj_t *vline = lv_obj_create(parent);
    lv_obj_set_pos(vline, UI_SCREEN_W / 2, 1354);
    lv_obj_set_size(vline, 1, 156);
    lv_obj_set_style_bg_color(vline, UI_COLOR_RULE_DIM, 0);
    lv_obj_set_style_bg_opa(vline, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(vline, 0, 0);
    lv_obj_set_style_radius(vline, 0, 0);
    lv_obj_clear_flag(vline, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *vram_k = ui_create_label(parent, "VRAM", &lv_font_montserrat_14, UI_COLOR_MUTED, 4);
    lv_obj_set_pos(vram_k, right_x, 1352);
    s_ui.vram_pct = ui_create_label(parent, "66%", &font_monolith_44, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_ui.vram_pct, right_x, 1392);
    s_ui.vram_sub = ui_create_label(parent, "10.6 / 16 GB", &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_set_pos(s_ui.vram_sub, right_x, 1460);
    s_ui.vram_bar = create_rule_fill(parent, right_x, 1502, col_w, UI_COLOR_WHITE);

    ui_create_hairline(parent, SWISS_MX, 1562, SWISS_INNER_W, UI_COLOR_RULE);

    // 底部整机功耗排版收尾
    lv_obj_t *tp_k = ui_create_label(parent, "SYSTEM DRAW", &lv_font_montserrat_14, UI_COLOR_MUTED, 4);
    lv_obj_set_pos(tp_k, SWISS_MX, 1608);
    lv_obj_t *tp_sub = ui_create_label(parent, "CPU + GPU PACKAGE", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(tp_sub, SWISS_MX, 1638);

    s_ui.total_pwr = ui_create_label(parent, "279W", &font_monolith_44, UI_COLOR_WHITE, 0);
    lv_obj_align(s_ui.total_pwr, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 1606);

    s_ui.last_hist_ver = UINT32_MAX;
    s_ui.last_cfg_ver = UINT32_MAX;
}

void face_swiss_update(const telemetry_snapshot_t *snap)
{
    const telemetry_metrics_t *m = &snap->smooth;
    const lv_color_t accent = ui_accent_color(snap->accent_rgb);
    char buf[48];

    if (snap->config_version != s_ui.last_cfg_ver) {
        s_ui.last_cfg_ver = snap->config_version;
        ui_label_set_text_if_changed(s_ui.cpu_chip, snap->cpu_short);
        ui_label_set_text_if_changed(s_ui.gpu_chip, snap->gpu_short);
        lv_chart_set_series_color(s_ui.gpu_chart, s_ui.gpu_ser, accent);
    }

    // 1. Hero
    if (m->fps > 1.0f) {
        ui_label_set_text_if_changed(s_ui.hero_kicker, "FRAME RATE");
        ui_label_set_text_if_changed(s_ui.hero_src, "ETW");
        TEL_FORMAT(buf, m, TEL_FPS, "%d", (int)lroundf(m->fps));
        ui_label_set_text_if_changed(s_ui.hero_val, buf);
        ui_label_set_text_if_changed(s_ui.hero_unit, "FPS");
        ui_set_text_color_if_changed(s_ui.hero_unit, accent);
        if (m->fps_1p_low > 1.0f) {
            TEL_FORMAT(buf, m, TEL_FPS_1P_LOW, "1%% LOW  %d", (int)lroundf(m->fps_1p_low));
        } else {
            snprintf(buf, sizeof(buf), "1%% LOW  --");
        }
        ui_label_set_text_if_changed(s_ui.hero_sub, buf);
        ui_label_set_text_if_changed(s_ui.hero_mid_tick, "120");
        ui_label_set_text_if_changed(s_ui.hero_max_tick, "240");
        set_rule_fill(s_ui.hero_bar, SWISS_INNER_W, (m->fps / 240.0f) * 100.0f, accent);
    } else {
        const float total_w = telemetry_has(m, TEL_POWER) ? m->cpu_power_w + m->gpu_power_w : 0.0f;
        ui_label_set_text_if_changed(s_ui.hero_kicker, "SYSTEM POWER");
        ui_label_set_text_if_changed(s_ui.hero_src, "IDLE");
        TEL_FORMAT(buf, m, TEL_POWER, "%d", (int)lroundf(total_w));
        ui_label_set_text_if_changed(s_ui.hero_val, buf);
        ui_label_set_text_if_changed(s_ui.hero_unit, "WATTS");
        ui_set_text_color_if_changed(s_ui.hero_unit, UI_COLOR_WHITE);
        TEL_FORMAT(buf, m, TEL_POWER, "CPU %dW  GPU %dW",
                 (int)lroundf(m->cpu_power_w), (int)lroundf(m->gpu_power_w));
        ui_label_set_text_if_changed(s_ui.hero_sub, buf);
        ui_label_set_text_if_changed(s_ui.hero_mid_tick, "200");
        ui_label_set_text_if_changed(s_ui.hero_max_tick, "400W");
        set_rule_fill(s_ui.hero_bar, SWISS_INNER_W, (total_w / 400.0f) * 100.0f, UI_COLOR_WHITE);
    }

    // 2. CPU
    TEL_FORMAT(buf, m, TEL_CPU_TEMP, "%d", (int)lroundf(m->cpu_temp));
    if (ui_label_set_text_if_changed(s_ui.cpu_temp, buf)) {
        lv_obj_update_layout(s_ui.cpu_temp);
        lv_obj_align_to(s_ui.cpu_deg, s_ui.cpu_temp, LV_ALIGN_OUT_RIGHT_TOP, 6, 6);
    }
    ui_set_text_color_if_changed(s_ui.cpu_temp, ui_temp_color_thresh(m->cpu_temp, snap->cpu_alert_c));

    TEL_FORMAT(buf, m, TEL_CPU_USAGE, "LOAD  %d%%", (int)lroundf(m->cpu_usage));
    ui_label_set_text_if_changed(s_ui.cpu_load_lbl, buf);
    TEL_FORMAT(buf, m, TEL_CPU_CLOCK_MHZ, "CLK  %.2fG", m->cpu_clock_mhz / 1000.0f);
    ui_label_set_text_if_changed(s_ui.cpu_clk_lbl, buf);
    TEL_FORMAT(buf, m, TEL_CPU_POWER_W, "PWR  %dW", (int)lroundf(m->cpu_power_w));
    ui_label_set_text_if_changed(s_ui.cpu_pwr_lbl, buf);

    const bool cpu_hot = (m->cpu_temp >= (float)snap->cpu_alert_c);
    const lv_color_t cpu_bar_col = cpu_hot ? UI_COLOR_RED : (m->cpu_usage >= 88.0f ? accent : UI_COLOR_WHITE);
    set_rule_fill(s_ui.cpu_bar, SWISS_INNER_W, m->cpu_usage, cpu_bar_col);
    TEL_FORMAT(buf, m, TEL_CPU_USAGE, "LOAD %d%%", (int)lroundf(m->cpu_usage));
    ui_label_set_text_if_changed(s_ui.cpu_bar_mid, buf);

    // 3. GPU
    TEL_FORMAT(buf, m, TEL_GPU_TEMP, "%d", (int)lroundf(m->gpu_temp));
    if (ui_label_set_text_if_changed(s_ui.gpu_temp, buf)) {
        lv_obj_update_layout(s_ui.gpu_temp);
        lv_obj_align_to(s_ui.gpu_deg, s_ui.gpu_temp, LV_ALIGN_OUT_RIGHT_TOP, 6, 6);
    }
    ui_set_text_color_if_changed(s_ui.gpu_temp, ui_temp_color_thresh(m->gpu_temp, snap->gpu_alert_c));

    TEL_FORMAT(buf, m, TEL_GPU_USAGE, "LOAD  %d%%", (int)lroundf(m->gpu_usage));
    ui_label_set_text_if_changed(s_ui.gpu_load_lbl, buf);
    TEL_FORMAT(buf, m, TEL_GPU_CLOCK_MHZ, "CLK  %dM", (int)lroundf(m->gpu_clock_mhz));
    ui_label_set_text_if_changed(s_ui.gpu_clk_lbl, buf);
    TEL_FORMAT(buf, m, TEL_GPU_POWER_W, "PWR  %dW", (int)lroundf(m->gpu_power_w));
    ui_label_set_text_if_changed(s_ui.gpu_pwr_lbl, buf);

    const bool gpu_hot = (m->gpu_temp >= (float)snap->gpu_alert_c);
    const lv_color_t gpu_bar_col = gpu_hot ? UI_COLOR_RED : (m->gpu_usage >= 75.0f ? accent : UI_COLOR_WHITE);
    set_rule_fill(s_ui.gpu_bar, SWISS_INNER_W, m->gpu_usage, gpu_bar_col);
    TEL_FORMAT(buf, m, TEL_GPU_USAGE, "LOAD %d%%", (int)lroundf(m->gpu_usage));
    ui_label_set_text_if_changed(s_ui.gpu_bar_mid, buf);

    // 4. Memory & System Draw
    const float ram_p = (m->ram_total_gb > 0.1f) ? (m->ram_used_gb / m->ram_total_gb * 100.0f) : 0.0f;
    TEL_FORMAT(buf, m, TEL_RAM, "%d%%", (int)lroundf(ram_p));
    ui_label_set_text_if_changed(s_ui.ram_pct, buf);
    TEL_FORMAT(buf, m, TEL_RAM, "%.1f / %.0f GB", m->ram_used_gb, m->ram_total_gb);
    ui_label_set_text_if_changed(s_ui.ram_sub, buf);
    set_rule_fill(s_ui.ram_bar, 172, ram_p, ram_p >= 85.0f ? accent : UI_COLOR_WHITE);

    const float vram_p = (m->vram_total_gb > 0.1f) ? (m->vram_used_gb / m->vram_total_gb * 100.0f) : 0.0f;
    TEL_FORMAT(buf, m, TEL_VRAM, "%d%%", (int)lroundf(vram_p));
    ui_label_set_text_if_changed(s_ui.vram_pct, buf);
    TEL_FORMAT(buf, m, TEL_VRAM, "%.1f / %.0f GB", m->vram_used_gb, m->vram_total_gb);
    ui_label_set_text_if_changed(s_ui.vram_sub, buf);
    set_rule_fill(s_ui.vram_bar, 172, vram_p, vram_p >= 85.0f ? accent : UI_COLOR_WHITE);

    TEL_FORMAT(buf, m, TEL_POWER, "%dW", (int)lroundf(m->cpu_power_w + m->gpu_power_w));
    ui_label_set_text_if_changed(s_ui.total_pwr, buf);

    // 5. History traces (only when hist_version ticks)
    if (snap->hist_version != s_ui.last_hist_ver) {
        s_ui.last_hist_ver = snap->hist_version;
        for (int i = 0; i < TELEMETRY_HISTORY_LEN; i++) {
            lv_chart_set_value_by_id(s_ui.cpu_chart, s_ui.cpu_ser, i, snap->hist_cpu_usage[i] < 0 ? LV_CHART_POINT_NONE : snap->hist_cpu_usage[i]);
            lv_chart_set_value_by_id(s_ui.gpu_chart, s_ui.gpu_ser, i, snap->hist_gpu_usage[i] < 0 ? LV_CHART_POINT_NONE : snap->hist_gpu_usage[i]);
        }
        lv_chart_refresh(s_ui.cpu_chart);
        lv_chart_refresh(s_ui.gpu_chart);
    }
}
