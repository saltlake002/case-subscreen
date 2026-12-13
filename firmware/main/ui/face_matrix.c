// -*- coding: utf-8 -*-
// 表盘 03「MATRIX / Nothing 点阵先锋」（与桌面悬浮副屏 Direct2D 1:1 泛光对齐版）
// 巨幅双层泛光圆点阵数字 + 迷你点阵单位 + 点状分隔线 + 32x14 纵深渐变均衡器 + 底部 38 点双色功耗条

#include "face_matrix.h"
#include "widgets/ui_dots.h"

#include <math.h>
#include <stdio.h>
#include <string.h>

#define MTX_MX      28
#define MTX_INNER_W (UI_SCREEN_W - MTX_MX * 2) // 384px

typedef struct {
    // Hero
    lv_obj_t *hero_cap_l;
    lv_obj_t *hero_cap_r;
    ui_dot_text_t hero_txt;
    lv_obj_t *hero_k1;
    lv_obj_t *hero_v1;
    lv_obj_t *hero_k2;
    lv_obj_t *hero_v2;
    ui_dot_text_t hero_unit_txt;
    ui_dot_bar_t hero_bar;
    lv_obj_t *hero_tick_mid;
    lv_obj_t *hero_tick_max;

    // CPU
    lv_obj_t *cpu_cap_l;
    lv_obj_t *cpu_cap_r;
    ui_dot_text_t cpu_txt;
    lv_obj_t *cpu_v1;
    lv_obj_t *cpu_v2;
    ui_dot_hist_t cpu_hist;

    // GPU
    lv_obj_t *gpu_cap_l;
    lv_obj_t *gpu_cap_r;
    ui_dot_text_t gpu_txt;
    lv_obj_t *gpu_v1;
    lv_obj_t *gpu_v2;
    ui_dot_hist_t gpu_hist;

    // Memory
    lv_obj_t *ram_cap_l;
    lv_obj_t *ram_cap_r;
    ui_dot_bar_t ram_bar;

    lv_obj_t *vram_cap_l;
    lv_obj_t *vram_cap_r;
    ui_dot_bar_t vram_bar;

    // Bottom Power Split Strip
    ui_dot_bar_t pwr_split;
    lv_obj_t *pwr_sub_lbl;
    lv_obj_t *total_pwr_lbl;
    lv_obj_t *total_pwr_unit;

    uint32_t last_hist_ver;
    uint32_t last_cfg_ver;
} matrix_ui_t;

static matrix_ui_t s_ui;

// Matrix 的点阵规格集中在这里，更新时只需要传入数值和信号色。
static const ui_dot_size_t hero_size = {15, 10};
static const ui_dot_size_t fps_size = {5, 4};
static const ui_dot_size_t watt_size = {7, 5};
static const ui_dot_size_t temp_size = {9, 6};

static ui_dot_bar_cfg_t bar_style(uint8_t rows, uint8_t accent_from, bool split)
{
    return (ui_dot_bar_cfg_t){.columns = 38, .rows = rows, .pitch = 10, .diameter = 6,
                              .accent_from = accent_from, .split = split};
}

static ui_dot_hist_cfg_t history_style(uint8_t accent_above)
{
    return (ui_dot_hist_cfg_t){.columns = 32, .rows = 14, .pitch_x = 12, .pitch_y = 15,
                               .diameter = 7, .accent_above = accent_above};
}

static void create_mtx_kv(lv_obj_t *parent, int32_t x, int32_t y, int32_t w,
                          const char *key, const char *val, lv_color_t vcol,
                          lv_obj_t **out_k, lv_obj_t **out_v)
{
    lv_obj_t *k = ui_create_label(parent, key, &font_monolith_14, UI_COLOR_MUTED, 1);
    lv_obj_set_pos(k, x, y);
    lv_obj_t *v = ui_create_label(parent, val, &font_monolith_14, vcol, 1);
    lv_obj_set_pos(v, x, y);
    lv_obj_set_width(v, w);
    lv_obj_set_style_text_align(v, LV_TEXT_ALIGN_RIGHT, 0);
    if (out_k != NULL) *out_k = k;
    *out_v = v;
}

void face_matrix_create(lv_obj_t *parent)
{
    lv_obj_set_style_bg_color(parent, UI_COLOR_BG_PURE, 0);
    lv_obj_set_style_bg_opa(parent, LV_OPA_COVER, 0);
    lv_obj_set_style_pad_all(parent, 0, 0);
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLLABLE);

    // ======================== HERO (y: 26 .. 326) ========================
    s_ui.hero_cap_l = ui_create_label(parent, "FPS // ETW", &font_monolith_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(s_ui.hero_cap_l, MTX_MX, 26);
    s_ui.hero_cap_r = ui_create_label(parent, "LIVE // SYNC", &font_monolith_14, UI_COLOR_DIM, 2);
    lv_obj_align(s_ui.hero_cap_r, LV_ALIGN_TOP_RIGHT, -MTX_MX, 26);

    ui_dot_text_create(parent, &s_ui.hero_txt,
                       (ui_box_t){MTX_MX - 4, 70, 282, 122}, hero_size);

    const int32_t sx_hero = MTX_MX + MTX_INNER_W - 108;
    create_mtx_kv(parent, sx_hero, 78,  108, "1%L", "118",  UI_COLOR_WHITE,  &s_ui.hero_k1, &s_ui.hero_v1);
    create_mtx_kv(parent, sx_hero, 104, 108, "FT",  "6.8M", UI_COLOR_SILVER, &s_ui.hero_k2, &s_ui.hero_v2);

    ui_dot_text_create(parent, &s_ui.hero_unit_txt,
                       (ui_box_t){MTX_MX + MTX_INNER_W - 98, 136, 102, 62}, fps_size);

    ui_dot_bar_create(parent, &s_ui.hero_bar,
                       (ui_box_t){MTX_MX - 2, 214, MTX_INNER_W + 4, 48}, bar_style(4, 32, false));

    lv_obj_t *ht0 = ui_create_label(parent, "0", &font_monolith_14, UI_COLOR_DIM, 1);
    lv_obj_set_pos(ht0, MTX_MX, 270);
    s_ui.hero_tick_mid = ui_create_label(parent, "120", &font_monolith_14, UI_COLOR_DIM, 1);
    lv_obj_align(s_ui.hero_tick_mid, LV_ALIGN_TOP_MID, 0, 270);
    s_ui.hero_tick_max = ui_create_label(parent, "240 FPS", &font_monolith_14, UI_COLOR_DIM, 1);
    lv_obj_align(s_ui.hero_tick_max, LV_ALIGN_TOP_RIGHT, -MTX_MX, 270);

    ui_create_dotted_rule(parent, MTX_MX, 324, MTX_INNER_W);

    // ======================== CPU MATRIX (y: 356 .. 806) ========================
    const int32_t cy = 356;
    const int32_t sx_blk = MTX_MX + MTX_INNER_W - 126;
    s_ui.cpu_cap_l = ui_create_label(parent, "CPU // 9850X3D", &font_monolith_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(s_ui.cpu_cap_l, MTX_MX, cy);
    s_ui.cpu_cap_r = ui_create_label(parent, "5.18 GHZ  64W", &font_monolith_14, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.cpu_cap_r, LV_ALIGN_TOP_RIGHT, -MTX_MX, cy);

    ui_dot_text_create(parent, &s_ui.cpu_txt,
                       (ui_box_t){MTX_MX - 4, cy + 40, 256, 80}, temp_size);

    create_mtx_kv(parent, sx_blk, cy + 56, 126, "LOAD", "44%", UI_COLOR_WHITE,  NULL, &s_ui.cpu_v1);
    create_mtx_kv(parent, sx_blk, cy + 86, 126, "TCTL", "OK",  UI_COLOR_SILVER, NULL, &s_ui.cpu_v2);

    ui_dot_hist_create(parent, &s_ui.cpu_hist,
                       (ui_box_t){MTX_MX - 4, cy + 154, MTX_INNER_W + 8, 222}, history_style(72));

    lv_obj_t *c_axis = ui_create_label(parent, "LOAD EQUALIZER // 32-SAMPLE MATRIX", &font_monolith_14, UI_COLOR_DIM, 1);
    lv_obj_set_pos(c_axis, MTX_MX, cy + 398);

    ui_create_dotted_rule(parent, MTX_MX, cy + 448, MTX_INNER_W);

    // ======================== GPU MATRIX (y: 836 .. 1286) ========================
    const int32_t gy = 836;
    s_ui.gpu_cap_l = ui_create_label(parent, "GPU // RX 7800 XT", &font_monolith_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(s_ui.gpu_cap_l, MTX_MX, gy);
    s_ui.gpu_cap_r = ui_create_label(parent, "2610 MHZ  215W", &font_monolith_14, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.gpu_cap_r, LV_ALIGN_TOP_RIGHT, -MTX_MX, gy);

    ui_dot_text_create(parent, &s_ui.gpu_txt,
                       (ui_box_t){MTX_MX - 4, gy + 40, 256, 80}, temp_size);

    create_mtx_kv(parent, sx_blk, gy + 56, 126, "LOAD", "80%",   UI_COLOR_WHITE,  NULL, &s_ui.gpu_v1);
    create_mtx_kv(parent, sx_blk, gy + 86, 126, "VRAM", "10.6G", UI_COLOR_SILVER, NULL, &s_ui.gpu_v2);

    ui_dot_hist_create(parent, &s_ui.gpu_hist,
                       (ui_box_t){MTX_MX - 4, gy + 154, MTX_INNER_W + 8, 222}, history_style(80));

    lv_obj_t *g_axis = ui_create_label(parent, "GPU ENGINE // 32-SAMPLE MATRIX", &font_monolith_14, UI_COLOR_DIM, 1);
    lv_obj_set_pos(g_axis, MTX_MX, gy + 398);

    ui_create_dotted_rule(parent, MTX_MX, gy + 448, MTX_INNER_W);

    // ======================== MEMORY DOT BARS (y: 1320 .. 1618) ========================
    s_ui.ram_cap_l = ui_create_label(parent, "RAM // 16.4 / 32 GB", &font_monolith_14, UI_COLOR_MUTED, 1);
    lv_obj_set_pos(s_ui.ram_cap_l, MTX_MX, 1320);
    s_ui.ram_cap_r = ui_create_label(parent, "51%", &font_monolith_16, UI_COLOR_WHITE, 0);
    lv_obj_align(s_ui.ram_cap_r, LV_ALIGN_TOP_RIGHT, -MTX_MX, 1318);

    ui_dot_bar_create(parent, &s_ui.ram_bar,
                       (ui_box_t){MTX_MX - 2, 1360, MTX_INNER_W + 4, 38}, bar_style(3, 32, false));

    s_ui.vram_cap_l = ui_create_label(parent, "VRAM // 10.6 / 16 GB", &font_monolith_14, UI_COLOR_MUTED, 1);
    lv_obj_set_pos(s_ui.vram_cap_l, MTX_MX, 1464);
    s_ui.vram_cap_r = ui_create_label(parent, "66%", &font_monolith_16, UI_COLOR_WHITE, 0);
    lv_obj_align(s_ui.vram_cap_r, LV_ALIGN_TOP_RIGHT, -MTX_MX, 1462);

    ui_dot_bar_create(parent, &s_ui.vram_bar,
                       (ui_box_t){MTX_MX - 2, 1504, MTX_INNER_W + 4, 38}, bar_style(3, 30, false));

    ui_create_dotted_rule(parent, MTX_MX, 1616, MTX_INNER_W);

    // ======================== 38-DOT POWER SPLIT STRIP (y: 1656 .. 1780) ========================
    ui_dot_bar_create(parent, &s_ui.pwr_split,
                       (ui_box_t){MTX_MX - 2, 1654, MTX_INNER_W + 4, 18}, bar_style(1, 0, true));

    lv_obj_t *tp_k = ui_create_label(parent, "TOTAL POWER // PACKAGE", &font_monolith_14, UI_COLOR_MUTED, 1);
    lv_obj_set_pos(tp_k, MTX_MX, 1702);
    s_ui.pwr_sub_lbl = ui_create_label(parent, "CPU 64W  /  GPU 215W", &font_monolith_14, UI_COLOR_DIM, 1);
    lv_obj_set_pos(s_ui.pwr_sub_lbl, MTX_MX, 1736);

    s_ui.total_pwr_unit = ui_create_label(parent, "W", &font_monolith_20, UI_COLOR_MUTED, 0);
    lv_obj_align(s_ui.total_pwr_unit, LV_ALIGN_TOP_RIGHT, -MTX_MX, 1716);
    s_ui.total_pwr_lbl = ui_create_label(parent, "279", &font_monolith_44, UI_COLOR_WHITE, 0);
    lv_obj_align_to(s_ui.total_pwr_lbl, s_ui.total_pwr_unit, LV_ALIGN_OUT_LEFT_BOTTOM, -6, 4);

    s_ui.last_hist_ver = UINT32_MAX;
    s_ui.last_cfg_ver = UINT32_MAX;
}

void face_matrix_update(const telemetry_snapshot_t *snap)
{
    const telemetry_metrics_t *m = &snap->smooth;
    const lv_color_t accent = ui_accent_color(snap->accent_rgb);
    char buf[48];

    if (snap->config_version != s_ui.last_cfg_ver) {
        s_ui.last_cfg_ver = snap->config_version;
        snprintf(buf, sizeof(buf), "CPU // %s", snap->cpu_short);
        ui_label_set_text_if_changed(s_ui.cpu_cap_l, buf);
        snprintf(buf, sizeof(buf), "GPU // %s", snap->gpu_short);
        ui_label_set_text_if_changed(s_ui.gpu_cap_l, buf);

        ui_dot_hist_color(&s_ui.cpu_hist, accent);
        ui_dot_hist_color(&s_ui.gpu_hist, accent);
    }

    // 1. Hero
    const float total_w = telemetry_has(m, TEL_POWER) ? (m->cpu_power_w + m->gpu_power_w) : 0.0f;
    if (m->fps > 1.0f) {
        ui_label_set_text_if_changed(s_ui.hero_cap_l, "FPS // ETW");
        ui_label_set_text_if_changed(s_ui.hero_cap_r, "LIVE // SYNC");
        TEL_FORMAT(buf, m, TEL_FPS, "%d", (int)lroundf(m->fps));
        ui_dot_text_set(&s_ui.hero_txt, buf, -1, accent);

        ui_label_set_text_if_changed(s_ui.hero_k1, "1%L");
        if (m->fps_1p_low > 1.0f) {
            TEL_FORMAT(buf, m, TEL_FPS_1P_LOW, "%d", (int)lroundf(m->fps_1p_low));
        } else {
            snprintf(buf, sizeof(buf), "--");
        }
        ui_label_set_text_if_changed(s_ui.hero_v1, buf);

        ui_label_set_text_if_changed(s_ui.hero_k2, "FT");
        TEL_FORMAT(buf, m, TEL_FPS, "%.1fM", 1000.0f / (m->fps > 1.0f ? m->fps : 1.0f));
        ui_label_set_text_if_changed(s_ui.hero_v2, buf);

        ui_dot_text_layout(&s_ui.hero_unit_txt, MTX_MX + MTX_INNER_W - 98, 136, fps_size);
        ui_dot_text_set(&s_ui.hero_unit_txt, "FPS", 0, accent);

        ui_label_set_text_if_changed(s_ui.hero_tick_mid, "120");
        ui_label_set_text_if_changed(s_ui.hero_tick_max, "240 FPS");
        ui_dot_bar_set(&s_ui.hero_bar, m->fps / 240.0f, accent);
    } else {
        ui_label_set_text_if_changed(s_ui.hero_cap_l, "POWER // IDLE");
        ui_label_set_text_if_changed(s_ui.hero_cap_r, "PACKAGE DRAW");
        TEL_FORMAT(buf, m, TEL_POWER, "%d", (int)lroundf(total_w));
        ui_dot_text_set(&s_ui.hero_txt, buf, -1, accent);

        ui_label_set_text_if_changed(s_ui.hero_k1, "CPU");
        TEL_FORMAT(buf, m, TEL_CPU_POWER_W, "%dW", (int)lroundf(m->cpu_power_w));
        ui_label_set_text_if_changed(s_ui.hero_v1, buf);

        ui_label_set_text_if_changed(s_ui.hero_k2, "GPU");
        TEL_FORMAT(buf, m, TEL_GPU_POWER_W, "%dW", (int)lroundf(m->gpu_power_w));
        ui_label_set_text_if_changed(s_ui.hero_v2, buf);

        ui_dot_text_layout(&s_ui.hero_unit_txt, MTX_MX + MTX_INNER_W - 48, 124, watt_size);
        ui_dot_text_set(&s_ui.hero_unit_txt, "W", 0, accent);

        ui_label_set_text_if_changed(s_ui.hero_tick_mid, "200");
        ui_label_set_text_if_changed(s_ui.hero_tick_max, "400 W");
        ui_dot_bar_set(&s_ui.hero_bar, total_w / 400.0f, accent);
    }

    // 2. CPU
    TEL_FORMAT(buf, m, TEL_CPU_CLOCK_MHZ | TEL_CPU_POWER_W, "%.2f GHZ  %dW",
               m->cpu_clock_mhz / 1000.0f, (int)lroundf(m->cpu_power_w));
    ui_label_set_text_if_changed(s_ui.cpu_cap_r, buf);

    const bool cpu_hot = (m->cpu_temp >= (float)snap->cpu_alert_c);
    TEL_FORMAT(buf, m, TEL_CPU_TEMP, "%ddC", (int)lroundf(m->cpu_temp));
    const char *cd = strchr(buf, 'd');
    const int32_t c_acc_from = cpu_hot ? 0 : (cd ? (int32_t)(cd - buf) : -1);
    ui_dot_text_set(&s_ui.cpu_txt, buf, c_acc_from, cpu_hot ? UI_COLOR_RED : accent);

    TEL_FORMAT(buf, m, TEL_CPU_USAGE, "%d%%", (int)lroundf(m->cpu_usage));
    ui_label_set_text_if_changed(s_ui.cpu_v1, buf);
    ui_label_set_text_if_changed(s_ui.cpu_v2, !telemetry_has(m, TEL_CPU_TEMP) ? "--" : (cpu_hot ? "HOT" : "OK"));
    ui_set_text_color_if_changed(s_ui.cpu_v2, cpu_hot ? UI_COLOR_RED : UI_COLOR_SILVER);

    // 3. GPU
    TEL_FORMAT(buf, m, TEL_GPU_CLOCK_MHZ | TEL_GPU_POWER_W, "%d MHZ  %dW",
               (int)lroundf(m->gpu_clock_mhz), (int)lroundf(m->gpu_power_w));
    ui_label_set_text_if_changed(s_ui.gpu_cap_r, buf);

    const bool gpu_hot = (m->gpu_temp >= (float)snap->gpu_alert_c);
    TEL_FORMAT(buf, m, TEL_GPU_TEMP, "%ddC", (int)lroundf(m->gpu_temp));
    const char *gd = strchr(buf, 'd');
    const int32_t g_acc_from = gpu_hot ? 0 : (gd ? (int32_t)(gd - buf) : -1);
    ui_dot_text_set(&s_ui.gpu_txt, buf, g_acc_from, gpu_hot ? UI_COLOR_RED : accent);

    TEL_FORMAT(buf, m, TEL_GPU_USAGE, "%d%%", (int)lroundf(m->gpu_usage));
    ui_label_set_text_if_changed(s_ui.gpu_v1, buf);
    TEL_FORMAT(buf, m, TEL_VRAM_USED_GB, "%.1fG", m->vram_used_gb);
    ui_label_set_text_if_changed(s_ui.gpu_v2, buf);

    // 4. Memory
    const float ram_f = (m->ram_total_gb > 0.1f) ? (m->ram_used_gb / m->ram_total_gb) : 0.0f;
    TEL_FORMAT(buf, m, TEL_RAM, "RAM // %.1f / %.0f GB", m->ram_used_gb, m->ram_total_gb);
    ui_label_set_text_if_changed(s_ui.ram_cap_l, buf);
    TEL_FORMAT(buf, m, TEL_RAM, "%d%%", (int)lroundf(ram_f * 100.0f));
    ui_label_set_text_if_changed(s_ui.ram_cap_r, buf);
    ui_dot_bar_set(&s_ui.ram_bar, ram_f, accent);

    const float vram_f = (m->vram_total_gb > 0.1f) ? (m->vram_used_gb / m->vram_total_gb) : 0.0f;
    TEL_FORMAT(buf, m, TEL_VRAM, "VRAM // %.1f / %.0f GB", m->vram_used_gb, m->vram_total_gb);
    ui_label_set_text_if_changed(s_ui.vram_cap_l, buf);
    TEL_FORMAT(buf, m, TEL_VRAM, "%d%%", (int)lroundf(vram_f * 100.0f));
    ui_label_set_text_if_changed(s_ui.vram_cap_r, buf);
    ui_dot_bar_set(&s_ui.vram_bar, vram_f, accent);

    // 5. Power split strip
    const float cf = (telemetry_has(m, TEL_POWER) && total_w > 0.5f)
                         ? ((m->cpu_power_w / total_w) < 0.0f ? 0.0f : ((m->cpu_power_w / total_w) > 1.0f ? 1.0f : (m->cpu_power_w / total_w)))
                         : 0.5f;
    ui_dot_bar_set(&s_ui.pwr_split, cf, accent);
    TEL_FORMAT(buf, m, TEL_POWER, "CPU %dW  /  GPU %dW",
               (int)lroundf(m->cpu_power_w), (int)lroundf(m->gpu_power_w));
    ui_label_set_text_if_changed(s_ui.pwr_sub_lbl, buf);

    TEL_FORMAT(buf, m, TEL_POWER, "%d", (int)lroundf(total_w));
    if (ui_label_set_text_if_changed(s_ui.total_pwr_lbl, buf)) {
        lv_obj_update_layout(s_ui.total_pwr_lbl);
        lv_obj_align_to(s_ui.total_pwr_lbl, s_ui.total_pwr_unit, LV_ALIGN_OUT_LEFT_BOTTOM, -6, 4);
    }

    // 6. 32-column dot equalizer (newest 32 samples)
    if (snap->hist_version != s_ui.last_hist_ver) {
        s_ui.last_hist_ver = snap->hist_version;
        ui_dot_hist_set(&s_ui.cpu_hist, snap->hist_cpu_usage, TELEMETRY_HISTORY_LEN);
        ui_dot_hist_set(&s_ui.gpu_hist, snap->hist_gpu_usage, TELEMETRY_HISTORY_LEN);
    }
}
