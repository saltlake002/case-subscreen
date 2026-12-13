// -*- coding: utf-8 -*-
// 04 AI — Monolith「MATRIX 光墙」（440x1844 无边框纯画布 · 概念方案 A 1:1 实装）
// 顶部：呼吸泛光状态 LED + 状态大字 + 20x12 全宽双层泛光点阵图腾（双螺旋光波 / 翠绿涟漪 / 琥珀感叹号 / 静谧呼吸）
// 中段：144px 悬浮读秒计时 + 今日实时快报 + 无边框双引擎泳道（全宽 38x3 泛光点阵心跳条）
// 底段：无边框 32x12 MATRIX 纵深渐变 + 峰顶双层泛光实时并发脉搏均衡器（点按任意位置置顶 T3 Code 并消警）
#include "mode_ai_beacon.h"
#include "widgets/ui_base.h"

#include <math.h>
#include <stdio.h>
#include <string.h>

#define BEACON_COLS 20
#define BEACON_ROWS 12
#define LANE_COLS   38
#define LANE_ROWS   3
#define PULSE_COLS  32
#define PULSE_ROWS  12

static mode_ai_beacon_callbacks_t s_cbs = {0};

static lv_obj_t *s_hdr_status = NULL;
static lv_obj_t *s_hero_dot_canvas = NULL;
static lv_obj_t *s_hero_state_lbl = NULL;
static lv_obj_t *s_hero_active_lbl = NULL;
static lv_obj_t *s_beacon_canvas = NULL;
static lv_obj_t *s_timer_lbl = NULL;
static lv_obj_t *s_headline_lbl = NULL;
static lv_obj_t *s_today_tok_lbl = NULL;
static lv_obj_t *s_today_cost_lbl = NULL;

typedef struct {
    lv_obj_t *badge;
    lv_obj_t *model_lbl;
    lv_obj_t *age_lbl;
    lv_obj_t *tok_lbl;
    lv_obj_t *strip_canvas;
    uint8_t   state;
    uint8_t   provider;
} engine_lane_t;

static engine_lane_t s_agy_lane = {0};
static engine_lane_t s_cdx_lane = {0};

static lv_obj_t *s_pulse_canvas = NULL;
// 滚动 32 槽位（每 2 秒推进一格 = 最近 64 秒）：高 4 位=Codex 高度(0..12)，低 4 位=Antigravity 高度(0..12)
static uint8_t s_pulse_hist[PULSE_COLS] = {0};
static float s_pulse_accum = 0.0f;

static lv_color_t s_accent_col = {0};
static uint8_t s_beacon_state = AI_STATE_STANDBY;
static float s_anim_phase = 0.0f;
static uint32_t s_last_ver = UINT32_MAX;

static lv_color_t state_color(uint8_t st, lv_color_t accent)
{
    const bool light = ui_theme_is_light();
    switch (st) {
        case AI_STATE_WORKING: return accent;
        case AI_STATE_READY:   return light ? lv_color_hex(0x16A34A) : lv_color_hex(0x22C55E);
        case AI_STATE_ATTN:    return light ? lv_color_hex(0xD97706) : lv_color_hex(0xF59E0B);
        default:               return UI_COLOR_MUTED;
    }
}

static const char *state_word(uint8_t st)
{
    switch (st) {
        case AI_STATE_WORKING: return "WORKING";
        case AI_STATE_READY:   return "READY";
        case AI_STATE_ATTN:    return "ATTN";
        default:               return "STANDBY";
    }
}

static void fmt_tokens_k(uint64_t tok_k, char *buf, size_t sz)
{
    if (tok_k >= 1000000ULL) {
        snprintf(buf, sz, "%.2fB", (double)tok_k / 1000000.0);
    } else if (tok_k >= 1000ULL) {
        const double m = (double)tok_k / 1000.0;
        if (m >= 100.0) snprintf(buf, sz, "%.0fM", m);
        else snprintf(buf, sz, "%.1fM", m);
    } else if (tok_k > 0ULL) {
        snprintf(buf, sz, "%lluK", (unsigned long long)tok_k);
    } else {
        snprintf(buf, sz, "0");
    }
}

static void fmt_cost_cents(uint32_t cents, char *buf, size_t sz)
{
    const double usd = (double)cents / 100.0;
    if (usd >= 1000.0) {
        snprintf(buf, sz, "$%.1fK", usd / 1000.0);
    } else if (usd >= 100.0) {
        snprintf(buf, sz, "$%.0f", usd);
    } else {
        snprintf(buf, sz, "$%.2f", usd);
    }
}

static void fmt_age_sec(uint8_t st, uint32_t age_s, char *buf, size_t sz)
{
    if (st == AI_STATE_WORKING) {
        snprintf(buf, sz, "ACTIVE NOW");
    } else if (st == AI_STATE_READY) {
        if (age_s < 60U) snprintf(buf, sz, "DONE %us AGO", (unsigned)age_s);
        else snprintf(buf, sz, "DONE %um AGO", (unsigned)(age_s / 60U));
    } else if (st == AI_STATE_ATTN) {
        snprintf(buf, sz, "NEEDS ATTENTION");
    } else if (age_s == 0 || age_s >= 86400U * 7U) {
        snprintf(buf, sz, "IDLE");
    } else if (age_s < 60U) {
        snprintf(buf, sz, "IDLE %us", (unsigned)age_s);
    } else if (age_s < 3600U) {
        snprintf(buf, sz, "IDLE %um", (unsigned)(age_s / 60U));
    } else {
        snprintf(buf, sz, "IDLE %uh", (unsigned)(age_s / 3600U));
    }
}

// 统一的 MATRIX 双层同心柔光 LED 绘制（纯黑/画廊白双主题自适应 + 峰值高光珠芯）
static inline void draw_led_dot_bloom(lv_layer_t *layer, int32_t cx, int32_t cy, int32_t rad,
                                      lv_color_t col, float intensity, bool hot_core)
{
    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = LV_RADIUS_CIRCLE;
    rd.border_width = 0;

    const bool light = ui_theme_is_light();
    const lv_color_t dim_col = UI_COLOR_DOT_OFF;

    if (intensity > 0.24f) {
        rd.bg_color = col;
        if (intensity > 0.48f) {
            const int32_t r_out = rad + 4;
            rd.bg_opa = (lv_opa_t)(intensity * (light ? 18.0f : 30.0f));
            lv_area_t oa = { cx - r_out, cy - r_out, cx + r_out, cy + r_out };
            lv_draw_rect(layer, &rd, &oa);
        }
        const int32_t r_in = rad + 2;
        rd.bg_opa = (lv_opa_t)(intensity * (light ? 34.0f : 56.0f));
        lv_area_t ia = { cx - r_in, cy - r_in, cx + r_in, cy + r_in };
        lv_draw_rect(layer, &rd, &ia);
    }

    lv_color_t core_col = (intensity > 0.05f)
                              ? lv_color_mix(col, dim_col, (lv_opa_t)(intensity * 255.0f))
                              : dim_col;
    if (hot_core && intensity > 0.74f) {
        core_col = lv_color_mix(lv_color_hex(0xFFFFFF), core_col, light ? 52 : 95);
    }
    rd.bg_color = core_col;
    rd.bg_opa = LV_OPA_COVER;
    lv_area_t ca = { cx - rad, cy - rad, cx + rad, cy + rad };
    lv_draw_rect(layer, &rd, &ca);
}

// 顶部呼吸泛光状态 LED
static void hero_dot_draw_cb(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    lv_layer_t *layer = lv_event_get_layer(e);
    lv_area_t box;
    lv_obj_get_coords(obj, &box);

    const int32_t cx = (box.x1 + box.x2) / 2;
    const int32_t cy = (box.y1 + box.y2) / 2;
    const lv_color_t col = state_color(s_beacon_state, s_accent_col);
    const float breath = (s_beacon_state == AI_STATE_STANDBY)
                             ? (0.28f + 0.16f * sinf(s_anim_phase * 1.2f))
                             : (0.68f + 0.32f * (0.5f + 0.5f * sinf(s_anim_phase * 3.0f)));
    draw_led_dot_bloom(layer, cx, cy, 7, col, breath, s_beacon_state != AI_STATE_STANDBY);
}

// 巨幅 20x12 全宽无边框点阵光墙图腾
static void beacon_matrix_draw_cb(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    lv_layer_t *layer = lv_event_get_layer(e);
    lv_area_t box;
    lv_obj_get_coords(obj, &box);

    const int32_t pitch_x = 20;
    const int32_t pitch_y = 28;
    const int32_t rad = 5;
    const int32_t grid_w = (BEACON_COLS - 1) * pitch_x;
    const int32_t grid_h = (BEACON_ROWS - 1) * pitch_y;
    const int32_t ox = box.x1 + (lv_area_get_width(&box) - grid_w) / 2;
    const int32_t oy = box.y1 + (lv_area_get_height(&box) - grid_h) / 2;

    const bool light = ui_theme_is_light();
    const lv_color_t lit_col = state_color(s_beacon_state, s_accent_col);
    const lv_color_t agy_col = light ? lv_color_hex(0x5B4CE6) : lv_color_hex(0x8B7CF6);

    const float cx = (float)(BEACON_COLS - 1) * 0.5f;
    const float cy = (float)(BEACON_ROWS - 1) * 0.5f;
    const float scan_x = cx * (1.0f + sinf(s_anim_phase * 1.9f));
    const float breath = 0.5f + 0.5f * sinf(s_anim_phase * 3.0f);
    const float ring_r = 1.2f + 8.5f * fmodf(s_anim_phase * 0.36f, 1.0f);

    for (int r = 0; r < BEACON_ROWS; r++) {
        for (int c = 0; c < BEACON_COLS; c++) {
            float intensity = 0.0f;
            lv_color_t col = lit_col;

            if (s_beacon_state == AI_STATE_WORKING) {
                // 双螺旋流体光波 + 水平能量扫频
                const float ang = (float)c * 0.42f - s_anim_phase * 2.8f;
                const float s_val = sinf(ang);
                const float w1 = s_val * 3.5f + cy;
                const float w2 = cosf(ang) * 3.5f + cy;
                const float d1 = fabsf((float)r - w1);
                const float d2 = fabsf((float)r - w2);
                const float h1 = expf(-(d1 * d1) / 2.3f);
                const float h2 = expf(-(d2 * d2) / 2.6f) * 0.78f;
                const float dx = (float)c - scan_x;
                const float sweep = expf(-(dx * dx) / 14.0f) * 0.50f;
                intensity = fminf(1.0f, fmaxf(h1, h2) * 0.88f + sweep);
                if (h2 > h1 && s_agy_lane.state == AI_STATE_WORKING) {
                    col = agy_col;
                }
            } else if (s_beacon_state == AI_STATE_READY) {
                // 翠绿声呐扩散涟漪 + 呼吸核心
                const float dist = hypotf((float)c - cx, ((float)r - cy) * 1.35f);
                const float ring = expf(-fabsf(dist - ring_r) * 1.05f);
                const float core = expf(-(dist * dist) / 14.0f) * (0.55f + 0.45f * breath);
                intensity = fminf(1.0f, core + ring * 0.75f);
            } else if (s_beacon_state == AI_STATE_ATTN) {
                // 超大号琥珀色点阵感叹号「！」+ 脉冲菱形外框
                const float ac = fabsf((float)c - cx);
                const float ar = fabsf((float)r - cy);
                const bool is_bar = (ac <= 1.2f) && (r >= 1 && r <= 7);
                const bool is_dot = (ac <= 1.2f) && (r >= 9 && r <= 10);
                const float border = ac + ar * 1.15f;
                if (is_bar || is_dot) {
                    intensity = 0.65f + 0.35f * breath;
                } else if (border >= 7.6f && border <= 9.2f) {
                    intensity = 0.25f + 0.45f * breath;
                }
            } else {
                // 待机静谧中心呼吸光核
                const float dist = hypotf((float)c - cx, ((float)r - cy) * 1.35f);
                intensity = expf(-(dist * dist) / 7.5f) * (0.16f + 0.24f * (0.5f + 0.5f * sinf(s_anim_phase * 1.0f)));
            }

            const int32_t px = ox + c * pitch_x;
            const int32_t py = oy + r * pitch_y;
            draw_led_dot_bloom(layer, px, py, rad, col, intensity, true);
        }
    }
}

// 全宽 38x3 引擎专属泛光点阵心跳条（对齐 05 TKN 38x3 栅格宽度）
static void lane_strip_draw_cb(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    const engine_lane_t *ln = (const engine_lane_t *)lv_event_get_user_data(e);
    if (ln == NULL) return;
    lv_layer_t *layer = lv_event_get_layer(e);
    lv_area_t box;
    lv_obj_get_coords(obj, &box);

    const int32_t pitch = 10;
    const int32_t rad = 3;
    const int32_t grid_w = (LANE_COLS - 1) * pitch;
    const int32_t grid_h = (LANE_ROWS - 1) * pitch;
    const int32_t x0 = box.x1 + (lv_area_get_width(&box) - grid_w) / 2;
    const int32_t y0 = box.y1 + (lv_area_get_height(&box) - grid_h) / 2;

    const lv_color_t base_col = (ln->provider == AI_PROV_ANTIGRAVITY)
                                    ? (ui_theme_is_light() ? lv_color_hex(0x5B4CE6) : lv_color_hex(0x8B7CF6))
                                    : s_accent_col;
    const lv_color_t lit_col = state_color(ln->state, base_col);
    const float wave_pos = fmodf(s_anim_phase * 13.0f + (ln->provider == AI_PROV_CODEX ? 12.0f : 0.0f), (float)LANE_COLS);

    for (int c = 0; c < LANE_COLS; c++) {
        float inten = 0.0f;
        if (ln->state == AI_STATE_WORKING) {
            float dist = fabsf((float)c - wave_pos);
            if (dist > (float)LANE_COLS * 0.5f) dist = (float)LANE_COLS - dist;
            const float head = expf(-(dist * dist) / 13.0f);
            const float ripple = 0.22f + 0.18f * sinf((float)c * 0.45f - s_anim_phase * 4.5f);
            inten = fminf(1.0f, head + ripple);
        } else if (ln->state == AI_STATE_READY) {
            inten = 0.55f + 0.25f * sinf(s_anim_phase * 2.4f + (float)c * 0.14f);
        } else if (ln->state == AI_STATE_ATTN) {
            inten = (c % 2 == 0) ? (0.45f + 0.50f * sinf(s_anim_phase * 4.0f)) : 0.12f;
        }

        const int32_t px = x0 + c * pitch;
        for (int r = 0; r < LANE_ROWS; r++) {
            const int32_t py = y0 + r * pitch;
            const float row_gain = (r == 1) ? 1.0f : 0.78f;
            const float eff = inten * row_gain;
            draw_led_dot_bloom(layer, px, py, rad, lit_col, eff, (r == 1 && eff > 0.78f));
        }
    }
}

// 底部无边框 32x12 MATRIX 实时并发脉搏均衡器
static void pulse_timeline_draw_cb(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    lv_layer_t *layer = lv_event_get_layer(e);
    lv_area_t box;
    lv_obj_get_coords(obj, &box);

    const int32_t pitch_x = 12;
    const int32_t pitch_y = 32;
    const int32_t rad = 4;
    const int32_t grid_w = (PULSE_COLS - 1) * pitch_x;
    const int32_t grid_h = (PULSE_ROWS - 1) * pitch_y;
    const int32_t x0 = box.x1 + (lv_area_get_width(&box) - grid_w) / 2;
    const int32_t y0 = box.y1 + (lv_area_get_height(&box) - grid_h) / 2;

    const bool light = ui_theme_is_light();
    const lv_color_t agy_col = light ? lv_color_hex(0x5B4CE6) : lv_color_hex(0x8B7CF6);
    const lv_color_t cdx_col = s_accent_col;

    for (int c = 0; c < PULSE_COLS; c++) {
        const uint8_t packed = s_pulse_hist[c];
        const int agy_h = (int)(packed & 0x0FU);
        const int cdx_h = (int)((packed >> 4) & 0x0FU);
        const int tot_h = LV_MIN(PULSE_ROWS, agy_h + cdx_h);
        const int32_t px = x0 + c * pitch_x;

        for (int r = 0; r < PULSE_ROWS; r++) {
            const int from_bot = (PULSE_ROWS - 1) - r;
            const int32_t py = y0 + r * pitch_y;

            if (from_bot < tot_h) {
                const lv_color_t col = (from_bot < agy_h) ? agy_col : cdx_col;
                const bool is_peak = (from_bot == tot_h - 1);
                const float ratio = (float)from_bot / (float)(tot_h > 1 ? (tot_h - 1) : 1);
                const float inten = is_peak ? 1.0f : (0.32f + 0.46f * ratio);
                draw_led_dot_bloom(layer, px, py, rad, col, inten, is_peak);
            } else {
                draw_led_dot_bloom(layer, px, py, rad, UI_COLOR_DOT_OFF, 0.0f, false);
            }
        }
    }
}

static void on_focus_clicked(lv_event_t *e)
{
    (void)e;
    ai_store_ack_local();
    if (s_cbs.on_action != NULL) {
        s_cbs.on_action("AI_FOCUS_T3");
    }
}

static void create_borderless_lane(lv_obj_t *parent, engine_lane_t *ln, int32_t y, const char *title, uint8_t prov)
{
    ln->provider = prov;
    ln->state = AI_STATE_STANDBY;

    lv_obj_t *ttl = ui_create_label(parent, title, &font_monolith_20, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(ttl, 24, y);

    ln->badge = ui_create_label(parent, "STANDBY", &font_monolith_20, UI_COLOR_DIM, 1);
    lv_obj_align(ln->badge, LV_ALIGN_TOP_RIGHT, -24, y);

    ln->model_lbl = ui_create_label(parent, "--", &font_monolith_28, UI_COLOR_WHITE, 1);
    lv_obj_set_pos(ln->model_lbl, 24, y + 36);
    lv_obj_set_width(ln->model_lbl, 392);
    lv_label_set_long_mode(ln->model_lbl, LV_LABEL_LONG_CLIP);

    ln->age_lbl = ui_create_label(parent, "IDLE", &font_monolith_20, UI_COLOR_DIM, 0);
    lv_obj_set_pos(ln->age_lbl, 24, y + 78);

    ln->tok_lbl = ui_create_label(parent, "TODAY 0", &font_monolith_20, UI_COLOR_MUTED, 0);
    lv_obj_align(ln->tok_lbl, LV_ALIGN_TOP_RIGHT, -24, y + 78);

    // 全宽 38x3 泛光点阵心跳条（无外框，与 05 TKN 点阵条等宽）
    ln->strip_canvas = lv_obj_create(parent);
    lv_obj_set_pos(ln->strip_canvas, 16, y + 114);
    lv_obj_set_size(ln->strip_canvas, 408, 44);
    lv_obj_set_style_bg_opa(ln->strip_canvas, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(ln->strip_canvas, 0, 0);
    lv_obj_set_style_pad_all(ln->strip_canvas, 0, 0);
    lv_obj_clear_flag(ln->strip_canvas, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_event_cb(ln->strip_canvas, lane_strip_draw_cb, LV_EVENT_DRAW_MAIN, ln);
}

void mode_ai_beacon_create(lv_obj_t *parent, const mode_ai_beacon_callbacks_t *cbs)
{
    if (cbs != NULL) s_cbs = *cbs;
    s_accent_col = UI_COLOR_RED;
    s_beacon_state = AI_STATE_STANDBY;
    s_anim_phase = 0.0f;
    s_pulse_accum = 0.0f;
    s_last_ver = UINT32_MAX;
    memset(s_pulse_hist, 0, sizeof(s_pulse_hist));

    // 纯画布无边框布局：整页点按任意位置均可置顶 T3 Code 并消警
    lv_obj_add_flag(parent, LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(parent, on_focus_clicked, LV_EVENT_CLICKED, NULL);

    // 1. 顶部标题栏 + MATRIX 点状分隔线（y=0..56）
    lv_obj_t *hdr = ui_create_label(parent, "04 // AI BEACON", &font_monolith_16, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(hdr, 24, 22);

    s_hdr_status = ui_create_label(parent, "AI • IDLE", &font_monolith_16, UI_COLOR_DIM, 1);
    lv_obj_align(s_hdr_status, LV_ALIGN_TOP_RIGHT, -24, 22);
    ui_create_dotted_rule(parent, 24, 56, 392);

    // 2. 顶部状态大字 + 呼吸泛光状态 LED（y=74..130）
    s_hero_dot_canvas = lv_obj_create(parent);
    lv_obj_set_pos(s_hero_dot_canvas, 16, 80);
    lv_obj_set_size(s_hero_dot_canvas, 34, 34);
    lv_obj_set_style_bg_opa(s_hero_dot_canvas, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(s_hero_dot_canvas, 0, 0);
    lv_obj_set_style_pad_all(s_hero_dot_canvas, 0, 0);
    lv_obj_clear_flag(s_hero_dot_canvas, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_event_cb(s_hero_dot_canvas, hero_dot_draw_cb, LV_EVENT_DRAW_MAIN, NULL);

    s_hero_state_lbl = ui_create_label(parent, "STANDBY", &font_monolith_44, UI_COLOR_WHITE, 2);
    lv_obj_set_pos(s_hero_state_lbl, 56, 74);

    s_hero_active_lbl = ui_create_label(parent, "0 ACTIVE", &font_monolith_20, UI_COLOR_MUTED, 1);
    lv_obj_align(s_hero_active_lbl, LV_ALIGN_TOP_RIGHT, -24, 88);

    // 3. 巨幅 20x12 全宽无边框双层泛光点阵图腾（y=146..502）
    s_beacon_canvas = lv_obj_create(parent);
    lv_obj_set_pos(s_beacon_canvas, 8, 146);
    lv_obj_set_size(s_beacon_canvas, 424, 356);
    lv_obj_set_style_bg_opa(s_beacon_canvas, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(s_beacon_canvas, 0, 0);
    lv_obj_set_style_pad_all(s_beacon_canvas, 0, 0);
    lv_obj_clear_flag(s_beacon_canvas, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_event_cb(s_beacon_canvas, beacon_matrix_draw_cb, LV_EVENT_DRAW_MAIN, NULL);

    // 4. 悬浮 144px 读秒计时 + 一句话状态 + 今日实时快报（y=514..812）
    s_timer_lbl = ui_create_label(parent, "00:00", &font_monolith_144, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_timer_lbl, -4, 0);
    lv_obj_align(s_timer_lbl, LV_ALIGN_TOP_MID, 0, 514);

    s_headline_lbl = ui_create_label(parent, "AI STANDBY", &font_monolith_20, UI_COLOR_MUTED, 1);
    lv_obj_set_width(s_headline_lbl, 392);
    lv_obj_set_style_text_align(s_headline_lbl, LV_TEXT_ALIGN_CENTER, 0);
    lv_label_set_long_mode(s_headline_lbl, LV_LABEL_LONG_CLIP);
    lv_obj_align(s_headline_lbl, LV_ALIGN_TOP_MID, 0, 678);

    lv_obj_t *tk_h = ui_create_label(parent, "TODAY TOKENS", &font_monolith_16, UI_COLOR_DIM, 1);
    lv_obj_set_pos(tk_h, 24, 728);
    s_today_tok_lbl = ui_create_label(parent, "0", &font_monolith_28, UI_COLOR_WHITE, 1);
    lv_obj_set_pos(s_today_tok_lbl, 24, 756);

    lv_obj_t *cs_h = ui_create_label(parent, "TODAY VALUE", &font_monolith_16, UI_COLOR_DIM, 1);
    lv_obj_align(cs_h, LV_ALIGN_TOP_RIGHT, -24, 728);
    s_today_cost_lbl = ui_create_label(parent, "$0.00", &font_monolith_28, UI_COLOR_WHITE, 1);
    lv_obj_align(s_today_cost_lbl, LV_ALIGN_TOP_RIGHT, -24, 756);

    ui_create_dotted_rule(parent, 24, 810, 392);

    // 5. 无边框双引擎实时泳道（y=834..1258）
    create_borderless_lane(parent, &s_agy_lane, 834,  "ANTIGRAVITY", AI_PROV_ANTIGRAVITY);
    ui_create_dotted_rule(parent, 24, 1028, 392);

    create_borderless_lane(parent, &s_cdx_lane, 1054, "CODEX",       AI_PROV_CODEX);
    ui_create_dotted_rule(parent, 24, 1254, 392);

    // 6. 无边框 32x12 MATRIX 实时脉搏均衡器（y=1282..1824）
    lv_obj_t *ph = ui_create_label(parent, "LIVE PULSE • 64S", &font_monolith_20, UI_COLOR_MUTED, 1);
    lv_obj_set_pos(ph, 24, 1282);
    lv_obj_t *pm = ui_create_label(parent, "AGY / CDX", &font_monolith_16, UI_COLOR_DIM, 1);
    lv_obj_align(pm, LV_ALIGN_TOP_RIGHT, -24, 1286);

    s_pulse_canvas = lv_obj_create(parent);
    lv_obj_set_pos(s_pulse_canvas, 12, 1330);
    lv_obj_set_size(s_pulse_canvas, 416, 412);
    lv_obj_set_style_bg_opa(s_pulse_canvas, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(s_pulse_canvas, 0, 0);
    lv_obj_set_style_pad_all(s_pulse_canvas, 0, 0);
    lv_obj_clear_flag(s_pulse_canvas, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_event_cb(s_pulse_canvas, pulse_timeline_draw_cb, LV_EVENT_DRAW_MAIN, NULL);

    lv_obj_t *ft_l = ui_create_label(parent, "CODEX + T3", &font_monolith_16, UI_COLOR_DIM, 1);
    lv_obj_set_pos(ft_l, 24, 1790);
    lv_obj_t *ft_r = ui_create_label(parent, "TAP TO FOCUS", &font_monolith_16, UI_COLOR_DIM, 1);
    lv_obj_align(ft_r, LV_ALIGN_TOP_RIGHT, -24, 1790);
}

void mode_ai_beacon_tick(float dt_sec, const ai_snapshot_t *ai)
{
    if (s_beacon_canvas == NULL) return;
    if (ai != NULL) {
        s_beacon_state = ai->beacon_state;
    }

    const float speed = (s_beacon_state == AI_STATE_WORKING) ? 1.8f :
                        (s_beacon_state == AI_STATE_ATTN)    ? 2.2f :
                        (s_beacon_state == AI_STATE_READY)   ? 1.4f : 0.6f;
    s_anim_phase += dt_sec * speed;
    if (s_anim_phase > 628.3185f) s_anim_phase -= 628.3185f;
    lv_obj_invalidate(s_beacon_canvas);
    if (s_hero_dot_canvas != NULL) {
        lv_obj_invalidate(s_hero_dot_canvas);
    }

    if (s_agy_lane.strip_canvas != NULL && s_agy_lane.state != AI_STATE_STANDBY) {
        lv_obj_invalidate(s_agy_lane.strip_canvas);
    }
    if (s_cdx_lane.strip_canvas != NULL && s_cdx_lane.state != AI_STATE_STANDBY) {
        lv_obj_invalidate(s_cdx_lane.strip_canvas);
    }

    // 每 2.0 秒推进一格 64 秒实时并发脉搏均衡器（最高 12 格）
    s_pulse_accum += dt_sec;
    if (s_pulse_accum >= 2.0f) {
        s_pulse_accum -= 2.0f;
        memmove(&s_pulse_hist[0], &s_pulse_hist[1], PULSE_COLS - 1);
        uint8_t ah = 0, ch = 0;
        if (ai != NULL) {
            if (ai->agy_state == AI_STATE_WORKING) {
                ah = (uint8_t)(5 + (int)(4.0f * (0.5f + 0.5f * sinf(s_anim_phase * 2.1f))));
            } else if (ai->agy_state == AI_STATE_READY) {
                ah = 2;
            }
            if (ai->codex_state == AI_STATE_WORKING) {
                ch = (uint8_t)(5 + (int)(4.0f * (0.5f + 0.5f * cosf(s_anim_phase * 1.7f))));
            } else if (ai->codex_state == AI_STATE_READY) {
                ch = 2;
            }
        }
        s_pulse_hist[PULSE_COLS - 1] = (uint8_t)(((ch & 0x0FU) << 4) | (ah & 0x0FU));
        if (s_pulse_canvas != NULL) {
            lv_obj_invalidate(s_pulse_canvas);
        }
    }
}

static void update_lane(engine_lane_t *ln, uint8_t st, uint32_t age_s, const char *model,
                        uint64_t today_tok_k, bool today_valid, lv_color_t accent)
{
    if (ln->badge == NULL) return;
    const bool st_changed = (ln->state != st);
    ln->state = st;
    const lv_color_t col = state_color(st, accent);
    const bool active = (st != AI_STATE_STANDBY);

    ui_label_set_text_if_changed(ln->badge, state_word(st));
    ui_set_text_color_if_changed(ln->badge, active ? col : UI_COLOR_DIM);
    ui_label_set_text_if_changed(ln->model_lbl, (model && model[0]) ? model : "--");

    char age_buf[32];
    fmt_age_sec(st, age_s, age_buf, sizeof(age_buf));
    ui_label_set_text_if_changed(ln->age_lbl, age_buf);
    ui_set_text_color_if_changed(ln->age_lbl, active ? col : UI_COLOR_DIM);

    char tk[16], tb[28];
    fmt_tokens_k(today_tok_k, tk, sizeof(tk));
    snprintf(tb, sizeof(tb), "TODAY %s", tk);
    ui_label_set_text_if_changed(ln->tok_lbl, today_valid ? tb : "TODAY --");

    if (st_changed && ln->strip_canvas != NULL) {
        lv_obj_invalidate(ln->strip_canvas);
    }
}

void mode_ai_beacon_update(const ai_snapshot_t *ai, const telemetry_snapshot_t *tel)
{
    if (ai == NULL || tel == NULL || s_hero_state_lbl == NULL) return;
    const lv_color_t next_accent = ui_accent_color(tel->accent_rgb);
    const bool accent_changed = !lv_color_eq(next_accent, s_accent_col);
    s_accent_col = next_accent;
    s_beacon_state = ai->beacon_state;

    if (ai->version == s_last_ver && !accent_changed) return;
    s_last_ver = ai->version;

    const lv_color_t st_col = state_color(ai->beacon_state, s_accent_col);
    ui_label_set_text_if_changed(s_hdr_status, ai->has_live ? "AI • LIVE" : "AI • IDLE");
    ui_set_text_color_if_changed(s_hdr_status, ai->has_live ? st_col : UI_COLOR_DIM);

    if (s_hero_dot_canvas != NULL) {
        lv_obj_invalidate(s_hero_dot_canvas);
    }
    ui_label_set_text_if_changed(s_hero_state_lbl, state_word(ai->beacon_state));
    ui_set_text_color_if_changed(s_hero_state_lbl,
                                 (ai->beacon_state == AI_STATE_STANDBY) ? UI_COLOR_WHITE : st_col);

    char act_buf[24];
    snprintf(act_buf, sizeof(act_buf), "%u ACTIVE", (unsigned)ai->active_cnt);
    ui_label_set_text_if_changed(s_hero_active_lbl, act_buf);

    char tbuf[16];
    const uint32_t mins = (ai->run_sec / 60U) % 100U;
    const uint32_t secs = ai->run_sec % 60U;
    snprintf(tbuf, sizeof(tbuf), "%02u:%02u", (unsigned)mins, (unsigned)secs);
    ui_label_set_text_if_changed(s_timer_lbl, tbuf);
    ui_set_text_color_if_changed(s_timer_lbl,
                                 (ai->beacon_state == AI_STATE_WORKING) ? UI_COLOR_WHITE : UI_COLOR_MUTED);

    ui_label_set_text_if_changed(s_headline_lbl, ai->headline[0] ? ai->headline : "AI STANDBY");

    char tok_buf[20], cost_buf[20];
    fmt_tokens_k(ai->today_tok_k, tok_buf, sizeof(tok_buf));
    fmt_cost_cents(ai->today_cost_cents, cost_buf, sizeof(cost_buf));
    const bool today_valid = (ai->usage_mask & (1U << 2)) != 0;
    ui_label_set_text_if_changed(s_today_tok_lbl, today_valid ? tok_buf : "--");
    ui_label_set_text_if_changed(s_today_cost_lbl, today_valid ? cost_buf : "--");

    const ai_usage_period_t *today = &ai->periods[2];
    update_lane(&s_agy_lane, ai->agy_state, ai->agy_age_s, ai->agy_model,
                today->agy_k, today_valid, ui_theme_is_light() ? lv_color_hex(0x5B4CE6) : lv_color_hex(0x8B7CF6));
    update_lane(&s_cdx_lane, ai->codex_state, ai->codex_age_s, ai->codex_model,
                today->codex_k, today_valid, s_accent_col);
}
