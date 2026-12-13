// -*- coding: utf-8 -*-
// 表盘 01「SWISS / 瑞士印刷 · 徕卡极简」（与桌面悬浮副屏 Direct2D 1:1 对齐版）
// 零卡片 · 1px 发丝线 · 144px 极细巨型数字 + 同行单位 + 双栏统计条 · 6px 圆角进度条 · 04 POWER 双色功耗配比条

#include "face_swiss.h"
#include "widgets/ui_scope.h"
#include "widgets/ui_base.h"
#include "widgets/ui_power.h"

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
    lv_obj_t *stat1_k;
    lv_obj_t *stat1_v;
    lv_obj_t *stat1_u;
    lv_obj_t *stat2_k;
    lv_obj_t *stat2_v;
    lv_obj_t *stat2_u;
    ui_capsule_t hero_bar;
    lv_obj_t *hero_mid_tick;
    lv_obj_t *hero_max_tick;

    // 01 CPU
    lv_obj_t *cpu_idx;
    lv_obj_t *cpu_chip;
    lv_obj_t *cpu_temp;
    lv_obj_t *cpu_deg;
    lv_obj_t *cpu_load_val;
    lv_obj_t *cpu_clk_val;
    lv_obj_t *cpu_pwr_val;
    ui_capsule_t cpu_bar;
    ui_scope_t cpu_scope;

    // 02 GPU
    lv_obj_t *gpu_idx;
    lv_obj_t *gpu_chip;
    lv_obj_t *gpu_temp;
    lv_obj_t *gpu_deg;
    lv_obj_t *gpu_load_val;
    lv_obj_t *gpu_clk_val;
    lv_obj_t *gpu_pwr_val;
    ui_capsule_t gpu_bar;
    ui_scope_t gpu_scope;

    // 03 Memory
    lv_obj_t *mem_idx;
    lv_obj_t *ram_pct;
    lv_obj_t *ram_unit;
    lv_obj_t *ram_sub;
    ui_capsule_t ram_bar;
    lv_obj_t *vram_pct;
    lv_obj_t *vram_unit;
    lv_obj_t *vram_sub;
    ui_capsule_t vram_bar;

    // 04 Power
    ui_power_block_t pwr;

    uint32_t last_hist_ver;
    uint32_t last_cfg_ver;
} swiss_ui_t;

static swiss_ui_t s_ui = {0};

static void create_kv_row(lv_obj_t *parent, int32_t x, int32_t y, int32_t w,
                          const char *key, const char *init_val, lv_color_t val_col,
                          lv_obj_t **out_val)
{
    lv_obj_t *k = ui_create_label(parent, key, &font_monolith_14, UI_COLOR_MUTED, 1);
    lv_obj_set_pos(k, x, y + 3);
    lv_obj_t *v = ui_create_label(parent, init_val, &font_monolith_16, val_col, 0);
    lv_obj_set_pos(v, x, y);
    lv_obj_set_width(v, w);
    lv_obj_set_style_text_align(v, LV_TEXT_ALIGN_RIGHT, 0);
    *out_val = v;
}

static void create_stat_col(lv_obj_t *parent, int32_t x, int32_t y,
                            const char *key, const char *val, const char *unit,
                            lv_obj_t **out_k, lv_obj_t **out_v, lv_obj_t **out_u)
{
    *out_k = ui_create_label(parent, key, &font_monolith_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(*out_k, x, y);
    *out_v = ui_create_label(parent, val, &font_monolith_28, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(*out_v, x, y + 24);
    *out_u = ui_create_label(parent, unit, &font_monolith_14, UI_COLOR_MUTED, 1);
    lv_obj_align_to(*out_u, *out_v, LV_ALIGN_OUT_RIGHT_BOTTOM, 6, -4);
}

void face_swiss_create(lv_obj_t *parent)
{
    lv_obj_set_style_bg_color(parent, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(parent, LV_OPA_COVER, 0);
    lv_obj_set_style_pad_all(parent, 0, 0);
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLLABLE);

    // ======================== HERO (y: 26 .. 374) ========================
    s_ui.hero_kicker = ui_create_label(parent, "FRAME RATE", &font_monolith_14, UI_COLOR_MUTED, 3);
    lv_obj_set_pos(s_ui.hero_kicker, SWISS_MX, 26);

    s_ui.hero_src = ui_create_label(parent, "ETW / LIVE", &font_monolith_14, UI_COLOR_DIM, 2);
    lv_obj_align(s_ui.hero_src, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 26);

    s_ui.hero_val = ui_create_label(parent, "148", &font_monolith_144, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.hero_val, -4, 0);
    lv_obj_set_pos(s_ui.hero_val, SWISS_MX - 4, 68);

    s_ui.hero_unit = ui_create_label(parent, "FPS", &font_monolith_20, UI_COLOR_RED, 3);
    lv_obj_align_to(s_ui.hero_unit, s_ui.hero_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 10, -8);

    create_stat_col(parent, SWISS_MX, 226, "1% LOW", "118", "FPS",
                    &s_ui.stat1_k, &s_ui.stat1_v, &s_ui.stat1_u);
    ui_create_vline(parent, SWISS_MX + 176, 230, 52, UI_COLOR_RULE_DIM);
    create_stat_col(parent, SWISS_MX + 196, 226, "FRAME TIME", "6.8", "MS",
                    &s_ui.stat2_k, &s_ui.stat2_v, &s_ui.stat2_u);

    s_ui.hero_bar = ui_create_capsule_bar(parent, SWISS_MX, 310, SWISS_INNER_W, 6, UI_COLOR_RED);

    lv_obj_t *h0 = ui_create_label(parent, "0", &font_monolith_14, UI_COLOR_DIM, 1);
    lv_obj_set_pos(h0, SWISS_MX, 328);
    s_ui.hero_mid_tick = ui_create_label(parent, "120", &font_monolith_14, UI_COLOR_DIM, 1);
    lv_obj_align(s_ui.hero_mid_tick, LV_ALIGN_TOP_MID, 0, 328);
    s_ui.hero_max_tick = ui_create_label(parent, "240", &font_monolith_14, UI_COLOR_DIM, 1);
    lv_obj_align(s_ui.hero_max_tick, LV_ALIGN_TOP_RIGHT, -SWISS_MX, 328);

    ui_create_hairline(parent, SWISS_MX, 374, SWISS_INNER_W, UI_COLOR_RULE);

    // ======================== 01 CPU (y: 404 .. 878) ========================
    const int32_t c_y = 404;
    s_ui.cpu_idx = ui_create_label(parent, "01", &font_monolith_14, UI_COLOR_RED, 2);
    lv_obj_set_pos(s_ui.cpu_idx, SWISS_MX, c_y + 2);
    lv_obj_t *c_tit = ui_create_label(parent, "CPU", &font_monolith_16, UI_COLOR_WHITE, 3);
    lv_obj_set_pos(c_tit, SWISS_MX + 32, c_y);
    s_ui.cpu_chip = ui_create_label(parent, "9850X3D", &font_monolith_14, UI_COLOR_DIM, 2);
    lv_obj_align(s_ui.cpu_chip, LV_ALIGN_TOP_RIGHT, -SWISS_MX, c_y + 2);

    s_ui.cpu_temp = ui_create_label(parent, "58", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.cpu_temp, -3, 0);
    lv_obj_set_pos(s_ui.cpu_temp, SWISS_MX - 2, c_y + 44);

    s_ui.cpu_deg = ui_create_label(parent, "°C", &font_monolith_24, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.cpu_deg, s_ui.cpu_temp, LV_ALIGN_OUT_RIGHT_TOP, 4, 6);

    const int32_t kx = SWISS_MX + SWISS_INNER_W - 156;
    create_kv_row(parent, kx, c_y + 44, 156, "LOAD",  "44%",      UI_COLOR_WHITE,  &s_ui.cpu_load_val);
    create_kv_row(parent, kx, c_y + 82, 156, "CLOCK", "5.18 GHz", UI_COLOR_SILVER, &s_ui.cpu_clk_val);
    create_kv_row(parent, kx, c_y + 120, 156, "POWER", "64 W",    UI_COLOR_SILVER, &s_ui.cpu_pwr_val);

    s_ui.cpu_bar = ui_create_capsule_bar(parent, SWISS_MX, c_y + 198, SWISS_INNER_W, 6, UI_COLOR_WHITE);

    ui_scope_create(parent, &s_ui.cpu_scope, (ui_box_t){SWISS_MX, c_y + 232, SWISS_INNER_W, 192},
                    UI_COLOR_WHITE, ui_scope_default_style());

    lv_obj_t *c_s0 = ui_create_label(parent, "LOAD / 60 S", &font_monolith_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(c_s0, SWISS_MX, c_y + 436);
    lv_obj_t *c_s1 = ui_create_label(parent, "NOW", &font_monolith_14, UI_COLOR_DIM, 2);
    lv_obj_align(c_s1, LV_ALIGN_TOP_RIGHT, -SWISS_MX, c_y + 436);

    ui_create_hairline(parent, SWISS_MX, c_y + 474, SWISS_INNER_W, UI_COLOR_RULE);

    // ======================== 02 GPU (y: 908 .. 1382) ========================
    const int32_t g_y = 908;
    s_ui.gpu_idx = ui_create_label(parent, "02", &font_monolith_14, UI_COLOR_RED, 2);
    lv_obj_set_pos(s_ui.gpu_idx, SWISS_MX, g_y + 2);
    lv_obj_t *g_tit = ui_create_label(parent, "GPU", &font_monolith_16, UI_COLOR_WHITE, 3);
    lv_obj_set_pos(g_tit, SWISS_MX + 32, g_y);
    s_ui.gpu_chip = ui_create_label(parent, "RX 7800 XT", &font_monolith_14, UI_COLOR_DIM, 2);
    lv_obj_align(s_ui.gpu_chip, LV_ALIGN_TOP_RIGHT, -SWISS_MX, g_y + 2);

    s_ui.gpu_temp = ui_create_label(parent, "66", &font_monolith_96, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.gpu_temp, -3, 0);
    lv_obj_set_pos(s_ui.gpu_temp, SWISS_MX - 2, g_y + 44);

    s_ui.gpu_deg = ui_create_label(parent, "°C", &font_monolith_24, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.gpu_deg, s_ui.gpu_temp, LV_ALIGN_OUT_RIGHT_TOP, 4, 6);

    create_kv_row(parent, kx, g_y + 44, 156, "LOAD",  "80%",      UI_COLOR_RED,    &s_ui.gpu_load_val);
    create_kv_row(parent, kx, g_y + 82, 156, "CLOCK", "2610 MHz", UI_COLOR_SILVER, &s_ui.gpu_clk_val);
    create_kv_row(parent, kx, g_y + 120, 156, "POWER", "215 W",   UI_COLOR_SILVER, &s_ui.gpu_pwr_val);

    s_ui.gpu_bar = ui_create_capsule_bar(parent, SWISS_MX, g_y + 198, SWISS_INNER_W, 6, UI_COLOR_RED);

    ui_scope_create(parent, &s_ui.gpu_scope, (ui_box_t){SWISS_MX, g_y + 232, SWISS_INNER_W, 192},
                    UI_COLOR_RED, ui_scope_default_style());

    lv_obj_t *g_s0 = ui_create_label(parent, "LOAD / 60 S", &font_monolith_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(g_s0, SWISS_MX, g_y + 436);
    lv_obj_t *g_s1 = ui_create_label(parent, "NOW", &font_monolith_14, UI_COLOR_DIM, 2);
    lv_obj_align(g_s1, LV_ALIGN_TOP_RIGHT, -SWISS_MX, g_y + 436);

    ui_create_hairline(parent, SWISS_MX, g_y + 474, SWISS_INNER_W, UI_COLOR_RULE);

    // ======================== 03 MEMORY (y: 1412 .. 1624) ========================
    s_ui.mem_idx = ui_create_label(parent, "03", &font_monolith_14, UI_COLOR_RED, 2);
    lv_obj_set_pos(s_ui.mem_idx, SWISS_MX, 1414);
    lv_obj_t *m_tit = ui_create_label(parent, "MEMORY", &font_monolith_16, UI_COLOR_WHITE, 3);
    lv_obj_set_pos(m_tit, SWISS_MX + 32, 1412);

    const int32_t col_w = 168;
    const int32_t right_x = SWISS_MX + SWISS_INNER_W - col_w;

    lv_obj_t *ram_k = ui_create_label(parent, "SYSTEM RAM", &font_monolith_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(ram_k, SWISS_MX, 1458);
    s_ui.ram_pct = ui_create_label(parent, "51", &font_monolith_44, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_ui.ram_pct, SWISS_MX - 2, 1488);
    s_ui.ram_unit = ui_create_label(parent, "%", &font_monolith_20, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.ram_unit, s_ui.ram_pct, LV_ALIGN_OUT_RIGHT_BOTTOM, 4, -4);
    s_ui.ram_sub = ui_create_label(parent, "16.4 / 32 GB", &font_monolith_16, UI_COLOR_SILVER, 0);
    lv_obj_set_pos(s_ui.ram_sub, SWISS_MX, 1544);
    s_ui.ram_bar = ui_create_capsule_bar(parent, SWISS_MX, 1582, col_w, 4, UI_COLOR_WHITE);

    ui_create_vline(parent, UI_SCREEN_W / 2, 1462, 124, UI_COLOR_RULE_DIM);

    lv_obj_t *vram_k = ui_create_label(parent, "VIDEO RAM", &font_monolith_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(vram_k, right_x, 1458);
    s_ui.vram_pct = ui_create_label(parent, "66", &font_monolith_44, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_ui.vram_pct, right_x - 2, 1488);
    s_ui.vram_unit = ui_create_label(parent, "%", &font_monolith_20, UI_COLOR_MUTED, 0);
    lv_obj_align_to(s_ui.vram_unit, s_ui.vram_pct, LV_ALIGN_OUT_RIGHT_BOTTOM, 4, -4);
    s_ui.vram_sub = ui_create_label(parent, "10.6 / 16 GB", &font_monolith_16, UI_COLOR_SILVER, 0);
    lv_obj_set_pos(s_ui.vram_sub, right_x, 1544);
    s_ui.vram_bar = ui_create_capsule_bar(parent, right_x, 1582, col_w, 4, UI_COLOR_WHITE);

    ui_create_hairline(parent, SWISS_MX, 1624, SWISS_INNER_W, UI_COLOR_RULE);

    // ======================== 04 POWER (y: 1654 .. 1824) ========================
    ui_power_block_create(parent, &s_ui.pwr, SWISS_MX, 1654, SWISS_INNER_W, "04");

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
        ui_set_text_color_if_changed(s_ui.cpu_idx, accent);
        ui_set_text_color_if_changed(s_ui.gpu_idx, accent);
        ui_set_text_color_if_changed(s_ui.mem_idx, accent);
        ui_scope_set_color(&s_ui.cpu_scope, UI_COLOR_WHITE);
        ui_scope_set_color(&s_ui.gpu_scope, accent);
    }

    // 1. Hero
    if (m->fps > 1.0f) {
        ui_label_set_text_if_changed(s_ui.hero_kicker, "FRAME RATE");
        ui_label_set_text_if_changed(s_ui.hero_src, "ETW / LIVE");
        TEL_FORMAT(buf, m, TEL_FPS, "%d", (int)lroundf(m->fps));
        const bool v_chg = ui_label_set_text_if_changed(s_ui.hero_val, buf);
        const bool u_chg = ui_label_set_text_if_changed(s_ui.hero_unit, "FPS");
        if (v_chg || u_chg) {
            lv_obj_update_layout(s_ui.hero_val);
            lv_obj_align_to(s_ui.hero_unit, s_ui.hero_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 10, -8);
        }
        ui_set_text_color_if_changed(s_ui.hero_unit, accent);

        ui_label_set_text_if_changed(s_ui.stat1_k, "1% LOW");
        if (m->fps_1p_low > 1.0f) {
            TEL_FORMAT(buf, m, TEL_FPS_1P_LOW, "%d", (int)lroundf(m->fps_1p_low));
        } else {
            snprintf(buf, sizeof(buf), "--");
        }
        if (ui_label_set_text_if_changed(s_ui.stat1_v, buf) | ui_label_set_text_if_changed(s_ui.stat1_u, "FPS")) {
            lv_obj_update_layout(s_ui.stat1_v);
            lv_obj_align_to(s_ui.stat1_u, s_ui.stat1_v, LV_ALIGN_OUT_RIGHT_BOTTOM, 6, -4);
        }

        ui_label_set_text_if_changed(s_ui.stat2_k, "FRAME TIME");
        TEL_FORMAT(buf, m, TEL_FPS, "%.1f", 1000.0f / (m->fps > 1.0f ? m->fps : 1.0f));
        if (ui_label_set_text_if_changed(s_ui.stat2_v, buf) | ui_label_set_text_if_changed(s_ui.stat2_u, "MS")) {
            lv_obj_update_layout(s_ui.stat2_v);
            lv_obj_align_to(s_ui.stat2_u, s_ui.stat2_v, LV_ALIGN_OUT_RIGHT_BOTTOM, 6, -4);
        }

        ui_label_set_text_if_changed(s_ui.hero_mid_tick, "120");
        ui_label_set_text_if_changed(s_ui.hero_max_tick, "240");
        ui_set_capsule_bar(&s_ui.hero_bar, (m->fps / 240.0f) * 100.0f, accent);
    } else {
        const float total_w = telemetry_has(m, TEL_POWER) ? (m->cpu_power_w + m->gpu_power_w) : 0.0f;
        ui_label_set_text_if_changed(s_ui.hero_kicker, "SYSTEM POWER");
        ui_label_set_text_if_changed(s_ui.hero_src, "IDLE");
        TEL_FORMAT(buf, m, TEL_POWER, "%d", (int)lroundf(total_w));
        const bool v_chg = ui_label_set_text_if_changed(s_ui.hero_val, buf);
        const bool u_chg = ui_label_set_text_if_changed(s_ui.hero_unit, "W");
        if (v_chg || u_chg) {
            lv_obj_update_layout(s_ui.hero_val);
            lv_obj_align_to(s_ui.hero_unit, s_ui.hero_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 10, -8);
        }
        ui_set_text_color_if_changed(s_ui.hero_unit, accent);

        ui_label_set_text_if_changed(s_ui.stat1_k, "CPU PACKAGE");
        TEL_FORMAT(buf, m, TEL_CPU_POWER_W, "%d", (int)lroundf(m->cpu_power_w));
        if (ui_label_set_text_if_changed(s_ui.stat1_v, buf) | ui_label_set_text_if_changed(s_ui.stat1_u, "W")) {
            lv_obj_update_layout(s_ui.stat1_v);
            lv_obj_align_to(s_ui.stat1_u, s_ui.stat1_v, LV_ALIGN_OUT_RIGHT_BOTTOM, 6, -4);
        }

        ui_label_set_text_if_changed(s_ui.stat2_k, "GPU BOARD");
        TEL_FORMAT(buf, m, TEL_GPU_POWER_W, "%d", (int)lroundf(m->gpu_power_w));
        if (ui_label_set_text_if_changed(s_ui.stat2_v, buf) | ui_label_set_text_if_changed(s_ui.stat2_u, "W")) {
            lv_obj_update_layout(s_ui.stat2_v);
            lv_obj_align_to(s_ui.stat2_u, s_ui.stat2_v, LV_ALIGN_OUT_RIGHT_BOTTOM, 6, -4);
        }

        ui_label_set_text_if_changed(s_ui.hero_mid_tick, "200");
        ui_label_set_text_if_changed(s_ui.hero_max_tick, "400 W");
        ui_set_capsule_bar(&s_ui.hero_bar, (total_w / 400.0f) * 100.0f, UI_COLOR_WHITE);
    }

    // 2. CPU
    const bool cpu_hot = (m->cpu_temp >= (float)snap->cpu_alert_c);
    const lv_color_t cpu_col = cpu_hot ? UI_COLOR_RED : (m->cpu_usage >= 88.0f ? accent : UI_COLOR_WHITE);
    TEL_FORMAT(buf, m, TEL_CPU_TEMP, "%d", (int)lroundf(m->cpu_temp));
    if (ui_label_set_text_if_changed(s_ui.cpu_temp, buf)) {
        lv_obj_update_layout(s_ui.cpu_temp);
        lv_obj_align_to(s_ui.cpu_deg, s_ui.cpu_temp, LV_ALIGN_OUT_RIGHT_TOP, 4, 6);
    }
    ui_set_text_color_if_changed(s_ui.cpu_temp, cpu_hot ? UI_COLOR_RED : UI_COLOR_WHITE);

    TEL_FORMAT(buf, m, TEL_CPU_USAGE, "%d%%", (int)lroundf(m->cpu_usage));
    ui_label_set_text_if_changed(s_ui.cpu_load_val, buf);
    ui_set_text_color_if_changed(s_ui.cpu_load_val, cpu_col);
    TEL_FORMAT(buf, m, TEL_CPU_CLOCK_MHZ, "%.2f GHz", m->cpu_clock_mhz / 1000.0f);
    ui_label_set_text_if_changed(s_ui.cpu_clk_val, buf);
    TEL_FORMAT(buf, m, TEL_CPU_POWER_W, "%d W", (int)lroundf(m->cpu_power_w));
    ui_label_set_text_if_changed(s_ui.cpu_pwr_val, buf);
    ui_set_capsule_bar(&s_ui.cpu_bar, m->cpu_usage, cpu_col);

    // 3. GPU
    const bool gpu_hot = (m->gpu_temp >= (float)snap->gpu_alert_c);
    const lv_color_t gpu_col = gpu_hot ? UI_COLOR_RED : (m->gpu_usage >= 75.0f ? accent : UI_COLOR_WHITE);
    TEL_FORMAT(buf, m, TEL_GPU_TEMP, "%d", (int)lroundf(m->gpu_temp));
    if (ui_label_set_text_if_changed(s_ui.gpu_temp, buf)) {
        lv_obj_update_layout(s_ui.gpu_temp);
        lv_obj_align_to(s_ui.gpu_deg, s_ui.gpu_temp, LV_ALIGN_OUT_RIGHT_TOP, 4, 6);
    }
    ui_set_text_color_if_changed(s_ui.gpu_temp, gpu_hot ? UI_COLOR_RED : UI_COLOR_WHITE);

    TEL_FORMAT(buf, m, TEL_GPU_USAGE, "%d%%", (int)lroundf(m->gpu_usage));
    ui_label_set_text_if_changed(s_ui.gpu_load_val, buf);
    ui_set_text_color_if_changed(s_ui.gpu_load_val, gpu_col);
    TEL_FORMAT(buf, m, TEL_GPU_CLOCK_MHZ, "%d MHz", (int)lroundf(m->gpu_clock_mhz));
    ui_label_set_text_if_changed(s_ui.gpu_clk_val, buf);
    TEL_FORMAT(buf, m, TEL_GPU_POWER_W, "%d W", (int)lroundf(m->gpu_power_w));
    ui_label_set_text_if_changed(s_ui.gpu_pwr_val, buf);
    ui_set_capsule_bar(&s_ui.gpu_bar, m->gpu_usage, gpu_col);

    // 4. Memory
    const float ram_p = (m->ram_total_gb > 0.1f) ? (m->ram_used_gb / m->ram_total_gb * 100.0f) : 0.0f;
    TEL_FORMAT(buf, m, TEL_RAM, "%d", (int)lroundf(ram_p));
    if (ui_label_set_text_if_changed(s_ui.ram_pct, buf)) {
        lv_obj_update_layout(s_ui.ram_pct);
        lv_obj_align_to(s_ui.ram_unit, s_ui.ram_pct, LV_ALIGN_OUT_RIGHT_BOTTOM, 4, -4);
    }
    TEL_FORMAT(buf, m, TEL_RAM, "%.1f / %.0f GB", m->ram_used_gb, m->ram_total_gb);
    ui_label_set_text_if_changed(s_ui.ram_sub, buf);
    ui_set_capsule_bar(&s_ui.ram_bar, ram_p, ram_p >= 85.0f ? accent : UI_COLOR_WHITE);

    const float vram_p = (m->vram_total_gb > 0.1f) ? (m->vram_used_gb / m->vram_total_gb * 100.0f) : 0.0f;
    TEL_FORMAT(buf, m, TEL_VRAM, "%d", (int)lroundf(vram_p));
    if (ui_label_set_text_if_changed(s_ui.vram_pct, buf)) {
        lv_obj_update_layout(s_ui.vram_pct);
        lv_obj_align_to(s_ui.vram_unit, s_ui.vram_pct, LV_ALIGN_OUT_RIGHT_BOTTOM, 4, -4);
    }
    TEL_FORMAT(buf, m, TEL_VRAM, "%.1f / %.0f GB", m->vram_used_gb, m->vram_total_gb);
    ui_label_set_text_if_changed(s_ui.vram_sub, buf);
    ui_set_capsule_bar(&s_ui.vram_bar, vram_p, vram_p >= 85.0f ? accent : UI_COLOR_WHITE);

    // 5. Power split block
    ui_power_block_update(&s_ui.pwr, telemetry_has(m, TEL_POWER), m->cpu_power_w, m->gpu_power_w, accent);

    // 6. History traces
    if (snap->hist_version != s_ui.last_hist_ver) {
        s_ui.last_hist_ver = snap->hist_version;
        ui_scope_set_values(&s_ui.cpu_scope, snap->hist_cpu_usage, TELEMETRY_HISTORY_LEN);
        ui_scope_set_values(&s_ui.gpu_scope, snap->hist_gpu_usage, TELEMETRY_HISTORY_LEN);
    }
}
