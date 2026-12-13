// -*- coding: utf-8 -*-
// 表盘 02「BRAUN / 博朗 · TE 仪器模块」（与桌面悬浮副屏 Direct2D 1:1 对齐版）
// 5 张圆角深灰工业仪器模块卡 · 物理毫米刻度尺 + 滑动游标 · 32 段圆角内存条 · 05 POWER 双色功耗配比条

#include "face_braun.h"
#include "widgets/ui_scope.h"
#include "widgets/ui_base.h"
#include "widgets/ui_power.h"
#include "widgets/ui_meter.h"

#include <math.h>
#include <stdio.h>

#define BRAUN_CARD_X   14
#define BRAUN_CARD_W   (UI_SCREEN_W - BRAUN_CARD_X * 2) // 412px
#define BRAUN_IX       22
#define BRAUN_INNER_W  (BRAUN_CARD_W - BRAUN_IX * 2)    // 368px

typedef struct {
    // 01 FPS / PWR
    lv_obj_t *hero_idx;
    lv_obj_t *hero_title;
    lv_obj_t *hero_pill;
    lv_obj_t *hero_pill_lbl;
    lv_obj_t *hero_val;
    lv_obj_t *hero_unit;
    lv_obj_t *hero_r1_k;
    lv_obj_t *hero_r1_v;
    lv_obj_t *hero_r2_k;
    lv_obj_t *hero_r2_v;
    lv_obj_t *hero_scale_lbls[5];
    ui_ruler_t hero_ruler;

    // 02 CPU
    lv_obj_t *cpu_idx;
    lv_obj_t *cpu_pill_lbl;
    lv_obj_t *cpu_val;
    lv_obj_t *cpu_deg;
    lv_obj_t *cpu_load_val;
    lv_obj_t *cpu_state_val;
    ui_ruler_t cpu_ruler;
    ui_scope_t cpu_scope;
    lv_obj_t *cpu_short_lbl;

    // 03 GPU
    lv_obj_t *gpu_idx;
    lv_obj_t *gpu_pill_lbl;
    lv_obj_t *gpu_val;
    lv_obj_t *gpu_deg;
    lv_obj_t *gpu_load_val;
    lv_obj_t *gpu_state_val;
    ui_ruler_t gpu_ruler;
    ui_scope_t gpu_scope;
    lv_obj_t *gpu_short_lbl;

    // 04 Memory
    lv_obj_t *mem_idx;
    lv_obj_t *ram_detail_lbl;
    lv_obj_t *ram_pct_lbl;
    ui_segments_t ram_bar;
    lv_obj_t *vram_detail_lbl;
    lv_obj_t *vram_pct_lbl;
    ui_segments_t vram_bar;

    // 05 Power
    ui_power_block_t pwr;

    uint32_t last_hist_ver;
    uint32_t last_cfg_ver;
} braun_ui_t;

static braun_ui_t s_ui = {0};

static lv_obj_t *create_round_pill(lv_obj_t *card, int32_t y, const char *txt,
                                   lv_color_t border_col, lv_color_t text_col,
                                   lv_obj_t **out_lbl)
{
    lv_obj_t *box = lv_obj_create(card);
    lv_obj_set_size(box, LV_SIZE_CONTENT, 28);
    lv_obj_align(box, LV_ALIGN_TOP_RIGHT, -BRAUN_IX, y);
    lv_obj_set_style_bg_color(box, UI_COLOR_SURFACE_HI, 0);
    lv_obj_set_style_bg_opa(box, LV_OPA_COVER, 0);
    lv_obj_set_style_border_color(box, border_col, 0);
    lv_obj_set_style_border_width(box, 1, 0);
    lv_obj_set_style_radius(box, 14, 0);
    lv_obj_set_style_pad_hor(box, 12, 0);
    lv_obj_set_style_pad_ver(box, 3, 0);
    lv_obj_clear_flag(box, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    *out_lbl = ui_create_label(box, txt, &font_monolith_14, text_col, 1);
    lv_obj_center(*out_lbl);
    return box;
}

static void create_kv_row(lv_obj_t *card, int32_t x, int32_t y, int32_t w,
                          const char *key, const char *val, lv_color_t val_col,
                          lv_obj_t **out_k, lv_obj_t **out_v)
{
    lv_obj_t *k = ui_create_label(card, key, &font_monolith_14, UI_COLOR_MUTED, 1);
    lv_obj_set_pos(k, x, y + 3);
    lv_obj_t *v = ui_create_label(card, val, &font_monolith_16, val_col, 0);
    lv_obj_set_pos(v, x, y);
    lv_obj_set_width(v, w);
    lv_obj_set_style_text_align(v, LV_TEXT_ALIGN_RIGHT, 0);
    if (out_k != NULL) *out_k = k;
    *out_v = v;
}

static void create_scale_row(lv_obj_t *card, int32_t y, const char *labels[5],
                             bool last_red, lv_obj_t *out_lbls[5])
{
    for (int i = 0; i < 5; i++) {
        const lv_color_t col = (last_red && i == 4) ? UI_COLOR_RED : UI_COLOR_DIM;
        lv_obj_t *l = ui_create_label(card, labels[i], &font_monolith_14, col, 1);
        if (i == 0) {
            lv_obj_set_pos(l, BRAUN_IX, y);
        } else if (i == 4) {
            lv_obj_align(l, LV_ALIGN_TOP_RIGHT, -BRAUN_IX, y);
        } else {
            const int32_t cx = BRAUN_IX + (BRAUN_INNER_W * i) / 4;
            lv_obj_set_pos(l, cx - 22, y);
            lv_obj_set_width(l, 44);
            lv_obj_set_style_text_align(l, LV_TEXT_ALIGN_CENTER, 0);
        }
        if (out_lbls != NULL) {
            out_lbls[i] = l;
        }
    }
}

void face_braun_create(lv_obj_t *parent)
{
    lv_obj_set_style_bg_color(parent, UI_COLOR_BG_BRAUN, 0);
    lv_obj_set_style_bg_opa(parent, LV_OPA_COVER, 0);
    lv_obj_set_style_pad_all(parent, 0, 0);
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLLABLE);

    const int32_t kv_x = BRAUN_IX + BRAUN_INNER_W - 144;

    // ======================== 01 FPS / PWR CARD (y: 16 .. 316) ========================
    lv_obj_t *c1 = ui_create_card(parent, BRAUN_CARD_X, 16, BRAUN_CARD_W, 300);
    s_ui.hero_idx = ui_create_label(c1, "01", &font_monolith_14, UI_COLOR_RED, 2);
    lv_obj_set_pos(s_ui.hero_idx, BRAUN_IX, 26);
    s_ui.hero_title = ui_create_label(c1, "FRAME RATE", &font_monolith_16, UI_COLOR_WHITE, 3);
    lv_obj_set_pos(s_ui.hero_title, BRAUN_IX + 32, 24);
    s_ui.hero_pill = create_round_pill(c1, 20, "ETW", UI_COLOR_RED, UI_COLOR_RED, &s_ui.hero_pill_lbl);

    s_ui.hero_val = ui_create_label(c1, "148", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.hero_val, -2, 0);
    lv_obj_set_pos(s_ui.hero_val, BRAUN_IX - 2, 68);
    s_ui.hero_unit = ui_create_label(c1, "FPS", &font_monolith_20, UI_COLOR_MUTED, 1);
    lv_obj_align_to(s_ui.hero_unit, s_ui.hero_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 8, -8);

    create_kv_row(c1, kv_x, 86, 144, "1% LOW", "118 FPS", UI_COLOR_WHITE,  &s_ui.hero_r1_k, &s_ui.hero_r1_v);
    create_kv_row(c1, kv_x, 122, 144, "FT",     "6.8 MS", UI_COLOR_SILVER, &s_ui.hero_r2_k, &s_ui.hero_r2_v);

    ui_ruler_create(c1, &s_ui.hero_ruler, (ui_box_t){BRAUN_IX, 180, BRAUN_INNER_W, 66}, 40, 1.1f);
    const char *fps_ticks[5] = { "0", "60", "120", "180", "240" };
    create_scale_row(c1, 254, fps_ticks, false, s_ui.hero_scale_lbls);

    // ======================== 02 CPU CARD (y: 330 .. 850) ========================
    lv_obj_t *c2 = ui_create_card(parent, BRAUN_CARD_X, 330, BRAUN_CARD_W, 520);
    s_ui.cpu_idx = ui_create_label(c2, "02", &font_monolith_14, UI_COLOR_RED, 2);
    lv_obj_set_pos(s_ui.cpu_idx, BRAUN_IX, 26);
    lv_obj_t *c2_t = ui_create_label(c2, "CPU", &font_monolith_16, UI_COLOR_WHITE, 3);
    lv_obj_set_pos(c2_t, BRAUN_IX + 32, 24);
    create_round_pill(c2, 20, "5.18 GHz / 64 W", UI_COLOR_RULE, UI_COLOR_SILVER, &s_ui.cpu_pill_lbl);

    s_ui.cpu_val = ui_create_label(c2, "58", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.cpu_val, -2, 0);
    lv_obj_set_pos(s_ui.cpu_val, BRAUN_IX - 2, 68);
    s_ui.cpu_deg = ui_create_label(c2, "°C", &font_monolith_24, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.cpu_deg, s_ui.cpu_val, LV_ALIGN_OUT_RIGHT_TOP, 4, 6);

    create_kv_row(c2, kv_x, 86, 144, "LOAD", "44%", UI_COLOR_WHITE,  NULL, &s_ui.cpu_load_val);
    create_kv_row(c2, kv_x, 122, 144, "TCTL", "OK", UI_COLOR_SILVER, NULL, &s_ui.cpu_state_val);

    ui_ruler_create(c2, &s_ui.cpu_ruler, (ui_box_t){BRAUN_IX, 180, BRAUN_INNER_W, 66}, 40, 0.775f);
    const char *temp_ticks[5] = { "20°", "40°", "60°", "80°", "100°" };
    create_scale_row(c2, 254, temp_ticks, true, NULL);

    ui_scope_create(c2, &s_ui.cpu_scope, (ui_box_t){BRAUN_IX, 300, BRAUN_INNER_W, 170},
                    UI_COLOR_WHITE, ui_scope_default_style());
    lv_obj_t *c2_s0 = ui_create_label(c2, "LOAD / 60 S", &font_monolith_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(c2_s0, BRAUN_IX, 484);
    s_ui.cpu_short_lbl = ui_create_label(c2, "9850X3D", &font_monolith_14, UI_COLOR_DIM, 2);
    lv_obj_align(s_ui.cpu_short_lbl, LV_ALIGN_TOP_RIGHT, -BRAUN_IX, 484);

    // ======================== 03 GPU CARD (y: 864 .. 1384) ========================
    lv_obj_t *c3 = ui_create_card(parent, BRAUN_CARD_X, 864, BRAUN_CARD_W, 520);
    s_ui.gpu_idx = ui_create_label(c3, "03", &font_monolith_14, UI_COLOR_RED, 2);
    lv_obj_set_pos(s_ui.gpu_idx, BRAUN_IX, 26);
    lv_obj_t *c3_t = ui_create_label(c3, "GPU", &font_monolith_16, UI_COLOR_WHITE, 3);
    lv_obj_set_pos(c3_t, BRAUN_IX + 32, 24);
    create_round_pill(c3, 20, "2610 MHz / 215 W", UI_COLOR_RULE, UI_COLOR_SILVER, &s_ui.gpu_pill_lbl);

    s_ui.gpu_val = ui_create_label(c3, "66", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.gpu_val, -2, 0);
    lv_obj_set_pos(s_ui.gpu_val, BRAUN_IX - 2, 68);
    s_ui.gpu_deg = ui_create_label(c3, "°C", &font_monolith_24, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.gpu_deg, s_ui.gpu_val, LV_ALIGN_OUT_RIGHT_TOP, 4, 6);

    create_kv_row(c3, kv_x, 86, 144, "LOAD", "80%", UI_COLOR_WHITE,  NULL, &s_ui.gpu_load_val);
    create_kv_row(c3, kv_x, 122, 144, "EDGE", "OK", UI_COLOR_SILVER, NULL, &s_ui.gpu_state_val);

    ui_ruler_create(c3, &s_ui.gpu_ruler, (ui_box_t){BRAUN_IX, 180, BRAUN_INNER_W, 66}, 40, 0.775f);
    create_scale_row(c3, 254, temp_ticks, true, NULL);

    ui_scope_create(c3, &s_ui.gpu_scope, (ui_box_t){BRAUN_IX, 300, BRAUN_INNER_W, 170},
                    UI_COLOR_RED, ui_scope_default_style());
    lv_obj_t *c3_s0 = ui_create_label(c3, "LOAD / 60 S", &font_monolith_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(c3_s0, BRAUN_IX, 484);
    s_ui.gpu_short_lbl = ui_create_label(c3, "RX 7800 XT", &font_monolith_14, UI_COLOR_DIM, 2);
    lv_obj_align(s_ui.gpu_short_lbl, LV_ALIGN_TOP_RIGHT, -BRAUN_IX, 484);

    // ======================== 04 MEMORY CARD (y: 1398 .. 1614) ========================
    lv_obj_t *c4 = ui_create_card(parent, BRAUN_CARD_X, 1398, BRAUN_CARD_W, 216);
    s_ui.mem_idx = ui_create_label(c4, "04", &font_monolith_14, UI_COLOR_RED, 2);
    lv_obj_set_pos(s_ui.mem_idx, BRAUN_IX, 26);
    lv_obj_t *c4_t = ui_create_label(c4, "MEMORY", &font_monolith_16, UI_COLOR_WHITE, 3);
    lv_obj_set_pos(c4_t, BRAUN_IX + 32, 24);

    // RAM row
    lv_obj_t *rk = ui_create_label(c4, "RAM", &font_monolith_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(rk, BRAUN_IX, 68);
    s_ui.ram_pct_lbl = ui_create_label(c4, "51%", &font_monolith_16, UI_COLOR_WHITE, 0);
    lv_obj_align(s_ui.ram_pct_lbl, LV_ALIGN_TOP_RIGHT, -BRAUN_IX, 66);
    s_ui.ram_detail_lbl = ui_create_label(c4, "16.4 / 32 GB", &font_monolith_14, UI_COLOR_MUTED, 0);
    lv_obj_align(s_ui.ram_detail_lbl, LV_ALIGN_TOP_RIGHT, -BRAUN_IX - 54, 68);

    ui_segments_create(c4, &s_ui.ram_bar, (ui_box_t){BRAUN_IX, 96, BRAUN_INNER_W, 24}, 32, 27);

    // VRAM row
    lv_obj_t *vk = ui_create_label(c4, "VRAM", &font_monolith_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(vk, BRAUN_IX, 134);
    s_ui.vram_pct_lbl = ui_create_label(c4, "66%", &font_monolith_16, UI_COLOR_WHITE, 0);
    lv_obj_align(s_ui.vram_pct_lbl, LV_ALIGN_TOP_RIGHT, -BRAUN_IX, 132);
    s_ui.vram_detail_lbl = ui_create_label(c4, "10.6 / 16 GB", &font_monolith_14, UI_COLOR_MUTED, 0);
    lv_obj_align(s_ui.vram_detail_lbl, LV_ALIGN_TOP_RIGHT, -BRAUN_IX - 54, 134);

    ui_segments_create(c4, &s_ui.vram_bar, (ui_box_t){BRAUN_IX, 162, BRAUN_INNER_W, 24}, 32, 27);

    // ======================== 05 POWER CARD (y: 1628 .. 1830) ========================
    lv_obj_t *c5 = ui_create_card(parent, BRAUN_CARD_X, 1628, BRAUN_CARD_W, 202);
    ui_power_block_create(c5, &s_ui.pwr, BRAUN_IX, 24, BRAUN_INNER_W, "05");

    s_ui.last_hist_ver = UINT32_MAX;
    s_ui.last_cfg_ver = UINT32_MAX;
}

void face_braun_update(const telemetry_snapshot_t *snap)
{
    const telemetry_metrics_t *m = &snap->smooth;
    const lv_color_t accent = ui_accent_color(snap->accent_rgb);
    char buf[64];

    if (snap->config_version != s_ui.last_cfg_ver) {
        s_ui.last_cfg_ver = snap->config_version;
        ui_label_set_text_if_changed(s_ui.cpu_short_lbl, snap->cpu_short);
        ui_label_set_text_if_changed(s_ui.gpu_short_lbl, snap->gpu_short);
        ui_set_text_color_if_changed(s_ui.hero_idx, accent);
        ui_set_text_color_if_changed(s_ui.cpu_idx, accent);
        ui_set_text_color_if_changed(s_ui.gpu_idx, accent);
        ui_set_text_color_if_changed(s_ui.mem_idx, accent);

        float cpu_hot_f = ((float)snap->cpu_alert_c - 20.0f) / 80.0f;
        float gpu_hot_f = ((float)snap->gpu_alert_c - 20.0f) / 80.0f;
        if (cpu_hot_f < 0.40f) cpu_hot_f = 0.40f;
        if (cpu_hot_f > 0.95f) cpu_hot_f = 0.95f;
        if (gpu_hot_f < 0.40f) gpu_hot_f = 0.40f;
        if (gpu_hot_f > 0.95f) gpu_hot_f = 0.95f;
        ui_ruler_style(&s_ui.hero_ruler, accent, 1.1f);
        ui_ruler_style(&s_ui.cpu_ruler, accent, cpu_hot_f);
        ui_ruler_style(&s_ui.gpu_ruler, accent, gpu_hot_f);
        ui_scope_set_color(&s_ui.cpu_scope, UI_COLOR_WHITE);
        ui_scope_set_color(&s_ui.gpu_scope, accent);
    }

    // 1. Hero
    if (m->fps > 1.0f) {
        ui_label_set_text_if_changed(s_ui.hero_title, "FRAME RATE");
        ui_label_set_text_if_changed(s_ui.hero_pill_lbl, "ETW");
        ui_set_border_color_if_changed(s_ui.hero_pill, accent);
        ui_set_text_color_if_changed(s_ui.hero_pill_lbl, accent);

        TEL_FORMAT(buf, m, TEL_FPS, "%d", (int)lroundf(m->fps));
        const bool v_chg = ui_label_set_text_if_changed(s_ui.hero_val, buf);
        const bool u_chg = ui_label_set_text_if_changed(s_ui.hero_unit, "FPS");
        if (v_chg || u_chg) {
            lv_obj_update_layout(s_ui.hero_val);
            lv_obj_align_to(s_ui.hero_unit, s_ui.hero_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 8, -8);
        }

        ui_label_set_text_if_changed(s_ui.hero_r1_k, "1% LOW");
        if (m->fps_1p_low > 1.0f) {
            TEL_FORMAT(buf, m, TEL_FPS_1P_LOW, "%d FPS", (int)lroundf(m->fps_1p_low));
        } else {
            snprintf(buf, sizeof(buf), "-- FPS");
        }
        ui_label_set_text_if_changed(s_ui.hero_r1_v, buf);
        ui_set_text_color_if_changed(s_ui.hero_r1_v, UI_COLOR_WHITE);

        ui_label_set_text_if_changed(s_ui.hero_r2_k, "FT");
        TEL_FORMAT(buf, m, TEL_FPS, "%.1f MS", 1000.0f / (m->fps > 1.0f ? m->fps : 1.0f));
        ui_label_set_text_if_changed(s_ui.hero_r2_v, buf);

        static const char *s_fps_t[5] = { "0", "60", "120", "180", "240" };
        for (int i = 0; i < 5; i++) ui_label_set_text_if_changed(s_ui.hero_scale_lbls[i], s_fps_t[i]);
        ui_ruler_set(&s_ui.hero_ruler, m->fps / 240.0f);
    } else {
        const float total_w = telemetry_has(m, TEL_POWER) ? (m->cpu_power_w + m->gpu_power_w) : 0.0f;
        ui_label_set_text_if_changed(s_ui.hero_title, "SYS POWER");
        ui_label_set_text_if_changed(s_ui.hero_pill_lbl, "IDLE");
        ui_set_border_color_if_changed(s_ui.hero_pill, UI_COLOR_RULE);
        ui_set_text_color_if_changed(s_ui.hero_pill_lbl, UI_COLOR_SILVER);

        TEL_FORMAT(buf, m, TEL_POWER, "%d", (int)lroundf(total_w));
        const bool v_chg = ui_label_set_text_if_changed(s_ui.hero_val, buf);
        const bool u_chg = ui_label_set_text_if_changed(s_ui.hero_unit, "W");
        if (v_chg || u_chg) {
            lv_obj_update_layout(s_ui.hero_val);
            lv_obj_align_to(s_ui.hero_unit, s_ui.hero_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 8, -8);
        }

        ui_label_set_text_if_changed(s_ui.hero_r1_k, "CPU");
        TEL_FORMAT(buf, m, TEL_CPU_POWER_W, "%d W", (int)lroundf(m->cpu_power_w));
        ui_label_set_text_if_changed(s_ui.hero_r1_v, buf);
        ui_set_text_color_if_changed(s_ui.hero_r1_v, UI_COLOR_SILVER);

        ui_label_set_text_if_changed(s_ui.hero_r2_k, "GPU");
        TEL_FORMAT(buf, m, TEL_GPU_POWER_W, "%d W", (int)lroundf(m->gpu_power_w));
        ui_label_set_text_if_changed(s_ui.hero_r2_v, buf);

        static const char *s_pwr_t[5] = { "0", "100", "200", "300", "400 W" };
        for (int i = 0; i < 5; i++) ui_label_set_text_if_changed(s_ui.hero_scale_lbls[i], s_pwr_t[i]);
        ui_ruler_set(&s_ui.hero_ruler, total_w / 400.0f);
    }

    // 2. CPU
    TEL_FORMAT(buf, m, TEL_CPU_CLOCK_MHZ | TEL_CPU_POWER_W, "%.2f GHz / %d W",
               m->cpu_clock_mhz / 1000.0f, (int)lroundf(m->cpu_power_w));
    ui_label_set_text_if_changed(s_ui.cpu_pill_lbl, buf);

    const bool cpu_alarm = (m->cpu_temp >= (float)snap->cpu_alert_c);
    TEL_FORMAT(buf, m, TEL_CPU_TEMP, "%d", (int)lroundf(m->cpu_temp));
    if (ui_label_set_text_if_changed(s_ui.cpu_val, buf)) {
        lv_obj_update_layout(s_ui.cpu_val);
        lv_obj_align_to(s_ui.cpu_deg, s_ui.cpu_val, LV_ALIGN_OUT_RIGHT_TOP, 4, 6);
    }
    ui_set_text_color_if_changed(s_ui.cpu_val, cpu_alarm ? UI_COLOR_RED : UI_COLOR_WHITE);

    TEL_FORMAT(buf, m, TEL_CPU_USAGE, "%d%%", (int)lroundf(m->cpu_usage));
    ui_label_set_text_if_changed(s_ui.cpu_load_val, buf);
    ui_label_set_text_if_changed(s_ui.cpu_state_val, !telemetry_has(m, TEL_CPU_TEMP) ? "--" : (cpu_alarm ? "HOT" : "OK"));
    ui_set_text_color_if_changed(s_ui.cpu_state_val, cpu_alarm ? UI_COLOR_RED : UI_COLOR_SILVER);
    ui_ruler_set(&s_ui.cpu_ruler, (m->cpu_temp - 20.0f) / 80.0f);

    // 3. GPU
    TEL_FORMAT(buf, m, TEL_GPU_CLOCK_MHZ | TEL_GPU_POWER_W, "%d MHz / %d W",
               (int)lroundf(m->gpu_clock_mhz), (int)lroundf(m->gpu_power_w));
    ui_label_set_text_if_changed(s_ui.gpu_pill_lbl, buf);

    const bool gpu_alarm = (m->gpu_temp >= (float)snap->gpu_alert_c);
    TEL_FORMAT(buf, m, TEL_GPU_TEMP, "%d", (int)lroundf(m->gpu_temp));
    if (ui_label_set_text_if_changed(s_ui.gpu_val, buf)) {
        lv_obj_update_layout(s_ui.gpu_val);
        lv_obj_align_to(s_ui.gpu_deg, s_ui.gpu_val, LV_ALIGN_OUT_RIGHT_TOP, 4, 6);
    }
    ui_set_text_color_if_changed(s_ui.gpu_val, gpu_alarm ? UI_COLOR_RED : UI_COLOR_WHITE);

    TEL_FORMAT(buf, m, TEL_GPU_USAGE, "%d%%", (int)lroundf(m->gpu_usage));
    ui_label_set_text_if_changed(s_ui.gpu_load_val, buf);
    ui_label_set_text_if_changed(s_ui.gpu_state_val, !telemetry_has(m, TEL_GPU_TEMP) ? "--" : (gpu_alarm ? "HOT" : "OK"));
    ui_set_text_color_if_changed(s_ui.gpu_state_val, gpu_alarm ? UI_COLOR_RED : UI_COLOR_SILVER);
    ui_ruler_set(&s_ui.gpu_ruler, (m->gpu_temp - 20.0f) / 80.0f);

    // 4. Memory
    const float ram_f = (m->ram_total_gb > 0.1f) ? (m->ram_used_gb / m->ram_total_gb) : 0.0f;
    const float vram_f = (m->vram_total_gb > 0.1f) ? (m->vram_used_gb / m->vram_total_gb) : 0.0f;
    const float ram = LV_CLAMP(0.0f, ram_f, 1.0f);
    const float vram = LV_CLAMP(0.0f, vram_f, 1.0f);
    ui_segments_set(&s_ui.ram_bar, ram, accent);
    ui_segments_set(&s_ui.vram_bar, vram, accent);

    TEL_FORMAT(buf, m, TEL_RAM, "%d%%", (int)lroundf(ram * 100.0f));
    ui_label_set_text_if_changed(s_ui.ram_pct_lbl, buf);
    TEL_FORMAT(buf, m, TEL_RAM, "%.1f / %.0f GB", m->ram_used_gb, m->ram_total_gb);
    ui_label_set_text_if_changed(s_ui.ram_detail_lbl, buf);

    TEL_FORMAT(buf, m, TEL_VRAM, "%d%%", (int)lroundf(vram * 100.0f));
    ui_label_set_text_if_changed(s_ui.vram_pct_lbl, buf);
    TEL_FORMAT(buf, m, TEL_VRAM, "%.1f / %.0f GB", m->vram_used_gb, m->vram_total_gb);
    ui_label_set_text_if_changed(s_ui.vram_detail_lbl, buf);

    // 5. Power split block
    ui_power_block_update(&s_ui.pwr, telemetry_has(m, TEL_POWER), m->cpu_power_w, m->gpu_power_w, accent);

    // 6. History traces
    if (snap->hist_version != s_ui.last_hist_ver) {
        s_ui.last_hist_ver = snap->hist_version;
        ui_scope_set_values(&s_ui.cpu_scope, snap->hist_cpu_usage, TELEMETRY_HISTORY_LEN);
        ui_scope_set_values(&s_ui.gpu_scope, snap->hist_gpu_usage, TELEMETRY_HISTORY_LEN);
    }
}
