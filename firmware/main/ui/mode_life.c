// -*- coding: utf-8 -*-
// 模态 05「LIF / 科学观测仓 MONO-BOT + 重力沙漏 + 极坐标功耗星盘粒子核心」（60Hz 去卡片工业美学版）
// 440x1844 瑞士无边框布局：
//   · 01 OBSERVATORY：徕卡取景器四角框 + 细线山脊地平线 + 天体星盘 + 侧边高度计刻度 + 大尺寸 MONO-BOT（点屏投喂爱心）↔ 重力沙漏
//   · 02 WATTAGE CORE：极坐标星盘（3 同心环 + 12 方位射线 + 72 罗盘刻度 + 中央实时功耗大字 + 56 颗轨道能量粒子 + 触屏冲击波）
//   · 03 底部瑞士无边框遥测微条

#include "mode_life.h"
#include "ui_theme.h"

#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define LIFE_MX        32
#define LIFE_INNER_W   (UI_SCREEN_W - LIFE_MX * 2) // 376px

#define TOP_W          376
#define TOP_H          668
#define GRID_W         26
#define GRID_H         46
#define CELL_P         14

#define REACT_W        376
#define REACT_H        650
#define REACT_PART_N   56
#define SAND_PART_N    140
#define SPARK_N        24

typedef enum {
    MOOD_CHILL = 0,
    MOOD_ACTIVE,
    MOOD_HOT,
    MOOD_ALERT,
} pet_mood_t;

typedef struct {
    float x, y, vx, vy;
    float life;
    bool accent;
} spark_t;

typedef struct {
    float x, y, vx, vy;
    bool hot;
} react_part_t;

typedef struct {
    float x, y, vx, vy;
    bool accent;
} sand_part_t;

typedef struct {
    lv_obj_t *idx_lbls[2];
    lv_obj_t *submode_btn;
    lv_obj_t *submode_lbl;
    lv_obj_t *top_canvas;
    lv_obj_t *mood_lbl;
    lv_obj_t *load_lbl;
    lv_obj_t *comfort_bar;
    lv_obj_t *react_canvas;
    lv_obj_t *core_w_lbl;
    lv_obj_t *core_unit_lbl;
    lv_obj_t *foot_cpu;
    lv_obj_t *foot_gpu;
    lv_obj_t *foot_pwr;
    lv_obj_t *foot_w_unit;

    lv_color_t accent;
    uint32_t last_cfg_ver;
} life_ui_t;

static life_ui_t s_ui = {0};

static bool s_inited_sim = false;
static bool s_hourglass_mode = false;
static uint32_t s_rng = 0x98507800U;
static float s_sim_t = 0.0f;
static pet_mood_t s_mood = MOOD_CHILL;
static float s_last_max_t = 48.0f;

static float s_pet_x = 13.0f;
static float s_pet_y = 40.0f;
static float s_pet_vx = 3.8f;
static float s_pet_vy = 0.0f;
static bool s_pet_right = true;
static float s_blink_t = 0.0f;
static float s_nap_t = 0.0f;
static bool s_napping = false;
static float s_happy_t = 0.0f;

static bool s_treat_active = false;
static float s_treat_x = 13.0f;
static float s_treat_y = 8.0f;
static float s_treat_vy = 0.0f;
static spark_t s_sparks[SPARK_N];

static sand_part_t s_sand[SAND_PART_N];
static float s_sand_flipped_t = 0.0f;

static react_part_t s_react[REACT_PART_N];
static float s_shock_x = 188.0f;
static float s_shock_y = 325.0f;
static float s_shock_r = 999.0f;
static float s_last_power_w = 90.0f;

static float rng_f(void)
{
    s_rng = s_rng * 1664525U + 1013904223U;
    return (float)((s_rng >> 8) & 0x00FFFFFFU) / 16777216.0f;
}

static void reset_hourglass(void)
{
    for (int i = 0; i < SAND_PART_N; i++) {
        const float row = (float)(i / 14);
        const float col = (float)(i % 14);
        s_sand[i].x = 104.0f + col * 12.0f + (rng_f() - 0.5f) * 6.0f;
        s_sand[i].y = 82.0f + row * 12.0f + rng_f() * 4.0f;
        s_sand[i].vx = (rng_f() - 0.5f) * 14.0f;
        s_sand[i].vy = 0.0f;
        s_sand[i].accent = (i % 5 == 0);
    }
    s_sand_flipped_t = 0.0f;
}

static void init_sim_once(void)
{
    if (s_inited_sim) return;
    s_inited_sim = true;
    memset(s_sparks, 0, sizeof(s_sparks));
    reset_hourglass();

    const float cx = (float)REACT_W * 0.5f;
    const float cy = (float)REACT_H * 0.5f;
    for (int i = 0; i < REACT_PART_N; i++) {
        const float ang = rng_f() * 6.2831853f;
        const float rad = 74.0f + rng_f() * 94.0f;
        s_react[i].x = cx + cosf(ang) * rad;
        s_react[i].y = cy + sinf(ang) * rad;
        const float spd = 34.0f + rng_f() * 62.0f;
        s_react[i].vx = -sinf(ang) * spd;
        s_react[i].vy = cosf(ang) * spd;
        s_react[i].hot = (i % 4 == 0);
    }
}

static void spawn_sparks(float gx, float gy, bool accent_only)
{
    for (int i = 0; i < SPARK_N; i++) {
        if (s_sparks[i].life <= 0.0f) {
            const float ang = rng_f() * 6.2831853f;
            const float spd = 4.0f + rng_f() * 9.0f;
            s_sparks[i].x = gx;
            s_sparks[i].y = gy;
            s_sparks[i].vx = cosf(ang) * spd;
            s_sparks[i].vy = sinf(ang) * spd - 4.0f;
            s_sparks[i].life = 0.45f + rng_f() * 0.45f;
            s_sparks[i].accent = accent_only || (rng_f() > 0.45f);
        }
    }
}

static void draw_pixel_dot(lv_layer_t *layer, int32_t x0, int32_t y0, int gx, int gy,
                           int32_t radius, lv_color_t col)
{
    if (gx < 0 || gx >= GRID_W || gy < 0 || gy >= GRID_H) return;
    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = LV_RADIUS_CIRCLE;
    rd.bg_opa = LV_OPA_COVER;
    rd.bg_color = col;
    const int32_t cx = x0 + 6 + gx * CELL_P + CELL_P / 2;
    const int32_t cy = y0 + 12 + gy * CELL_P + CELL_P / 2;
    lv_area_t a = { cx - radius, cy - radius, cx + radius, cy + radius };
    lv_draw_rect(layer, &rd, &a);
}

static void on_top_canvas_draw(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    lv_layer_t *layer = lv_event_get_layer(e);
    lv_area_t c;
    lv_obj_get_coords(obj, &c);
    const int32_t x0 = c.x1;
    const int32_t y0 = c.y1;
    const int32_t x1 = c.x2;
    const int32_t y1 = c.y2;
    const lv_color_t acc = s_ui.accent;

    // 徕卡取景器四角框（去全边框！）
    lv_draw_rect_dsc_t bd;
    lv_draw_rect_dsc_init(&bd);
    bd.radius = 0;
    bd.bg_opa = LV_OPA_COVER;
    bd.bg_color = UI_COLOR_SILVER;
    const int32_t L = 18;
    lv_area_t corners[8] = {
        { x0, y0, x0 + L, y0 + 1 },           { x0, y0, x0 + 1, y0 + L },
        { x1 - L, y0, x1, y0 + 1 },           { x1 - 1, y0, x1, y0 + L },
        { x0, y1 - 1, x0 + L, y1 },           { x0, y1 - L, x0 + 1, y1 },
        { x1 - L, y1 - 1, x1, y1 },           { x1 - 1, y1 - L, x1, y1 },
    };
    for (int i = 0; i < 8; i++) lv_draw_rect(layer, &bd, &corners[i]);

    if (s_hourglass_mode) {
        // 极简瑞士细线物理重力沙漏
        lv_draw_line_dsc_t ld;
        lv_draw_line_dsc_init(&ld);
        ld.color = UI_COLOR_RULE;
        ld.width = 2;
        const float cx = (float)x0 + (float)TOP_W * 0.5f;
        ld.p1.x = (float)x0 + 48.0f;  ld.p1.y = (float)y0 + 48.0f;
        ld.p2.x = (float)x1 - 48.0f;  ld.p2.y = (float)y0 + 48.0f;
        lv_draw_line(layer, &ld);
        ld.p1.x = (float)x0 + 48.0f;  ld.p1.y = (float)y1 - 48.0f;
        ld.p2.x = (float)x1 - 48.0f;  ld.p2.y = (float)y1 - 48.0f;
        lv_draw_line(layer, &ld);
        ld.p1.x = (float)x0 + 54.0f;  ld.p1.y = (float)y0 + 52.0f;
        ld.p2.x = cx - 10.0f;         ld.p2.y = (float)y0 + (float)TOP_H * 0.5f;
        lv_draw_line(layer, &ld);
        ld.p1.x = (float)x1 - 54.0f;  ld.p1.y = (float)y0 + 52.0f;
        ld.p2.x = cx + 10.0f;         ld.p2.y = (float)y0 + (float)TOP_H * 0.5f;
        lv_draw_line(layer, &ld);
        ld.p1.x = cx - 10.0f;         ld.p1.y = (float)y0 + (float)TOP_H * 0.5f;
        ld.p2.x = (float)x0 + 54.0f;  ld.p2.y = (float)y1 - 52.0f;
        lv_draw_line(layer, &ld);
        ld.p1.x = cx + 10.0f;         ld.p1.y = (float)y0 + (float)TOP_H * 0.5f;
        ld.p2.x = (float)x1 - 54.0f;  ld.p2.y = (float)y1 - 52.0f;
        lv_draw_line(layer, &ld);

        lv_draw_rect_dsc_t pd;
        lv_draw_rect_dsc_init(&pd);
        pd.radius = LV_RADIUS_CIRCLE;
        pd.bg_opa = LV_OPA_COVER;
        for (int i = 0; i < SAND_PART_N; i++) {
            const int32_t sx = x0 + (int32_t)lroundf(s_sand[i].x);
            const int32_t sy = y0 + (int32_t)lroundf(s_sand[i].y);
            pd.bg_color = s_sand[i].accent ? acc : UI_COLOR_WHITE;
            lv_area_t a = { sx - 3, sy - 3, sx + 3, sy + 3 };
            lv_draw_rect(layer, &pd, &a);
        }
        return;
    }

    // ======================== 科学观测仓背景：点阵网格 + 天体星盘 + 山脊剪影 + 高度计刻度 ========================
    lv_draw_rect_dsc_t gd;
    lv_draw_rect_dsc_init(&gd);
    gd.radius = LV_RADIUS_CIRCLE;
    gd.bg_opa = LV_OPA_COVER;
    gd.bg_color = UI_COLOR_RULE;
    for (int gy = 0; gy < 10; gy++) {
        for (int gx = 0; gx < 8; gx++) {
            const int32_t px = x0 + 22 + gx * 47;
            const int32_t py = y0 + 54 + gy * 56;
            lv_area_t d = { px, py, px + 1, py + 1 };
            lv_draw_rect(layer, &gd, &d);
        }
    }

    // 右上角极简天体星盘
    const int32_t mx = x1 - 72;
    const int32_t my = y0 + 116;
    lv_draw_arc_dsc_t ad;
    lv_draw_arc_dsc_init(&ad);
    ad.center.x = mx;
    ad.center.y = my;
    ad.radius = 26;
    ad.width = 1;
    ad.start_angle = 0;
    ad.end_angle = 360;
    ad.color = UI_COLOR_RULE;
    lv_draw_arc(layer, &ad);
    gd.bg_color = (s_mood >= MOOD_HOT) ? acc : UI_COLOR_SILVER;
    lv_area_t moon_core = { mx - 7, my - 7, mx + 7, my + 7 };
    lv_draw_rect(layer, &gd, &moon_core);

    // 右侧微缩高度计刻度
    bd.bg_color = UI_COLOR_RULE;
    for (int t = 0; t < 16; t++) {
        const int32_t ty = y0 + 84 + t * 30;
        const bool maj = (t % 4 == 0);
        bd.bg_color = maj ? UI_COLOR_MUTED : UI_COLOR_RULE;
        lv_area_t tk = { x1 - (maj ? 14 : 8), ty, x1 - 4, ty };
        lv_draw_rect(layer, &bd, &tk);
    }

    // 中部极简细线山脊地平线剪影
    lv_draw_line_dsc_t rld;
    lv_draw_line_dsc_init(&rld);
    rld.color = UI_COLOR_RULE;
    rld.width = 1;
    const float ridge_y = (float)y0 + 368.0f;
    for (int seg = 0; seg < 24; seg++) {
        const float px1 = (float)(x0 + 14) + ((float)(TOP_W - 28) * (float)seg) / 24.0f;
        const float px2 = (float)(x0 + 14) + ((float)(TOP_W - 28) * (float)(seg + 1)) / 24.0f;
        const float h1 = fabsf(sinf((float)seg * 0.42f) * 44.0f + cosf((float)seg * 0.85f) * 24.0f);
        const float h2 = fabsf(sinf((float)(seg + 1) * 0.42f) * 44.0f + cosf((float)(seg + 1) * 0.85f) * 24.0f);
        rld.p1.x = px1; rld.p1.y = ridge_y - h1;
        rld.p2.x = px2; rld.p2.y = ridge_y - h2;
        lv_draw_line(layer, &rld);
    }

    // 地面基准线 + 9 格标尺刻度
    const int32_t floor_y = y1 - 66;
    bd.bg_color = UI_COLOR_RULE;
    lv_area_t fl = { x0 + 12, floor_y, x1 - 12, floor_y };
    lv_draw_rect(layer, &bd, &fl);
    bd.bg_color = UI_COLOR_DIM;
    for (int t = 0; t <= 8; t++) {
        const int32_t tx = x0 + 12 + ((TOP_W - 24) * t) / 8;
        lv_area_t tk = { tx, floor_y, tx, floor_y + ((t % 4 == 0) ? 7 : 3) };
        lv_draw_rect(layer, &bd, &tk);
    }

    // 氛围气象粒子
    const float weather_spd = (s_mood >= MOOD_HOT) ? -10.0f : 5.5f;
    for (int i = 0; i < 12; i++) {
        const float px = fmodf((float)(i * 7 + 3) + s_sim_t * 0.9f, (float)GRID_W);
        float py = fmodf((float)(i * 11) + s_sim_t * weather_spd, 34.0f);
        if (py < 0.0f) py += 34.0f;
        draw_pixel_dot(layer, x0, y0, (int)px, (int)py + 1, 2, (s_mood >= MOOD_HOT) ? acc : UI_COLOR_DIM);
    }

    // ======================== 大尺寸 MONO-BOT 像素机器人（14px 点距） ========================
    const int px = (int)lroundf(s_pet_x);
    const int py = (int)lroundf(s_pet_y);
    const int bob = (!s_napping && fabsf(s_pet_vy) < 0.5f) ? ((int)(s_sim_t * 5.0f) & 1) : 0;

    // 地面动态投影
    const int32_t sh_cx = x0 + 6 + px * CELL_P + CELL_P / 2;
    const int32_t lift = (40 - py) > 0 ? (40 - py) : 0;
    const int32_t sh_hw = (54 - lift * 3) > 22 ? (54 - lift * 3) : 22;
    lv_draw_rect_dsc_t shd;
    lv_draw_rect_dsc_init(&shd);
    shd.radius = 3;
    shd.bg_opa = LV_OPA_COVER;
    shd.bg_color = UI_COLOR_TRACK;
    lv_area_t sh = { sh_cx - sh_hw, floor_y - 3, sh_cx + sh_hw, floor_y + 2 };
    lv_draw_rect(layer, &shd, &sh);

    // 天线 + 发光信标
    draw_pixel_dot(layer, x0, y0, px, py - 6 - bob, 3, UI_COLOR_SILVER);
    const bool ant_pulse = ((int)(s_sim_t * (s_mood == MOOD_ALERT ? 10.0f : 2.5f)) & 1) == 0;
    draw_pixel_dot(layer, x0, y0, px, py - 7 - bob, 5, (s_mood == MOOD_ALERT || ant_pulse) ? acc : UI_COLOR_MUTED);

    // 10x6 圆角机身 + 深色面罩
    for (int dy = -5; dy <= 0; dy++) {
        for (int dx = -4; dx <= 5; dx++) {
            if ((dy == -5 || dy == 0) && (dx == -4 || dx == 5)) continue;
            const bool is_visor = (dy == -3 || dy == -2) && (dx >= -2 && dx <= 3);
            draw_pixel_dot(layer, x0, y0, px + dx, py + dy - bob, 5, is_visor ? UI_COLOR_BG : UI_COLOR_WHITE);
        }
    }

    // 表情眼睛
    const bool blinking = (s_blink_t > 0.0f && s_blink_t < 0.14f);
    const lv_color_t eye_col = (s_mood == MOOD_ALERT) ? UI_COLOR_RED : acc;
    if (s_napping || blinking) {
        draw_pixel_dot(layer, x0, y0, px - 1, py - 2 - bob, 3, UI_COLOR_SILVER);
        draw_pixel_dot(layer, x0, y0, px + 2, py - 2 - bob, 3, UI_COLOR_SILVER);
    } else if (s_happy_t > 0.0f) {
        draw_pixel_dot(layer, x0, y0, px - 1, py - 3 - bob, 5, acc);
        draw_pixel_dot(layer, x0, y0, px + 2, py - 3 - bob, 5, acc);
        // 像素爱心
        const int hx = px;
        const int hy = py - 9;
        draw_pixel_dot(layer, x0, y0, hx - 1, hy - 1, 4, acc);
        draw_pixel_dot(layer, x0, y0, hx + 1, hy - 1, 4, acc);
        draw_pixel_dot(layer, x0, y0, hx - 1, hy, 4, acc);
        draw_pixel_dot(layer, x0, y0, hx, hy, 4, acc);
        draw_pixel_dot(layer, x0, y0, hx + 1, hy, 4, acc);
        draw_pixel_dot(layer, x0, y0, hx, hy + 1, 4, acc);
    } else {
        const int ex = s_pet_right ? 1 : 0;
        draw_pixel_dot(layer, x0, y0, px - 2 + ex, py - 3 - bob, 5, eye_col);
        draw_pixel_dot(layer, x0, y0, px + 2 + ex, py - 3 - bob, 5, eye_col);
    }

    // 双脚
    const int step = (!s_napping && fabsf(s_pet_vx) > 0.5f) ? (((int)(s_sim_t * 9.0f) & 1) ? 1 : -1) : 0;
    draw_pixel_dot(layer, x0, y0, px - 2, py + 1 + (step > 0 ? 0 : -1), 4, UI_COLOR_SILVER);
    draw_pixel_dot(layer, x0, y0, px + 3, py + 1 + (step < 0 ? 0 : -1), 4, UI_COLOR_SILVER);

    // 投喂方块 & 火花
    if (s_treat_active) {
        draw_pixel_dot(layer, x0, y0, (int)lroundf(s_treat_x), (int)lroundf(s_treat_y), 5, acc);
    }
    for (int i = 0; i < SPARK_N; i++) {
        if (s_sparks[i].life > 0.0f) {
            draw_pixel_dot(layer, x0, y0, (int)lroundf(s_sparks[i].x), (int)lroundf(s_sparks[i].y),
                           3, s_sparks[i].accent ? acc : UI_COLOR_WHITE);
        }
    }
}

// 极坐标星盘功耗粒子反应堆自绘（3 同心环 + 12 射线 + 72 罗盘刻度 + 56 轨道粒子 + 冲击波）
static void on_react_canvas_draw(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    lv_layer_t *layer = lv_event_get_layer(e);
    lv_area_t c;
    lv_obj_get_coords(obj, &c);
    const int32_t x0 = c.x1;
    const int32_t y0 = c.y1;
    const float cx = (float)(c.x1 + c.x2) * 0.5f;
    const float cy = (float)(c.y1 + c.y2) * 0.5f;
    const lv_color_t acc = s_ui.accent;

    // 3 同心星盘圆环
    lv_draw_arc_dsc_t ad;
    lv_draw_arc_dsc_init(&ad);
    ad.center.x = (int32_t)lroundf(cx);
    ad.center.y = (int32_t)lroundf(cy);
    ad.start_angle = 0;
    ad.end_angle = 360;
    ad.width = 1;
    ad.color = UI_COLOR_RULE;
    ad.radius = 120;
    lv_draw_arc(layer, &ad);
    ad.color = UI_COLOR_RULE_DIM;
    ad.radius = 174;
    lv_draw_arc(layer, &ad);

    // 12 方位射线 + 72 外圈罗盘刻度
    lv_draw_line_dsc_t ld;
    lv_draw_line_dsc_init(&ld);
    ld.width = 1;
    ld.color = UI_COLOR_RULE_DIM;
    for (int i = 0; i < 12; i++) {
        const float ang = (float)i * 6.2831853f / 12.0f;
        ld.p1.x = cx + cosf(ang) * 62.0f;
        ld.p1.y = cy + sinf(ang) * 62.0f;
        ld.p2.x = cx + cosf(ang) * 174.0f;
        ld.p2.y = cy + sinf(ang) * 174.0f;
        lv_draw_line(layer, &ld);
    }
    for (int i = 0; i < 72; i++) {
        const float ang = (float)i * 6.2831853f / 72.0f;
        const bool maj = (i % 6 == 0);
        const float r0 = maj ? 166.0f : 170.0f;
        ld.color = maj ? UI_COLOR_SILVER : UI_COLOR_RULE;
        ld.p1.x = cx + cosf(ang) * r0;
        ld.p1.y = cy + sinf(ang) * r0;
        ld.p2.x = cx + cosf(ang) * 178.0f;
        ld.p2.y = cy + sinf(ang) * 178.0f;
        lv_draw_line(layer, &ld);
    }

    // 触屏冲击波环
    if (s_shock_r < 220.0f) {
        ad.center.x = x0 + (int32_t)lroundf(s_shock_x);
        ad.center.y = y0 + (int32_t)lroundf(s_shock_y);
        ad.radius = (uint16_t)lroundf(s_shock_r);
        ad.width = 2;
        ad.color = acc;
        lv_draw_arc(layer, &ad);
    }

    // 56 颗功耗驱动轨道粒子 + 速度微拖尾
    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = LV_RADIUS_CIRCLE;
    rd.bg_opa = LV_OPA_COVER;
    for (int i = 0; i < REACT_PART_N; i++) {
        const float px = (float)x0 + s_react[i].x;
        const float py = (float)y0 + s_react[i].y;
        const float dx = px - cx;
        const float dy = py - cy;
        if (dx * dx + dy * dy < 60.0f * 60.0f) continue; // 让开中央核心数字区
        const int32_t r = s_react[i].hot ? 4 : 2;
        rd.bg_color = s_react[i].hot ? acc : ((i & 1) ? UI_COLOR_WHITE : UI_COLOR_SILVER);
        lv_area_t p = { (int32_t)px - r, (int32_t)py - r, (int32_t)px + r, (int32_t)py + r };
        lv_draw_rect(layer, &rd, &p);
    }

    // 中央核心圆底 + 信号色边框
    rd.bg_color = UI_COLOR_BG;
    rd.border_width = 2;
    rd.border_color = acc;
    lv_area_t core = { (int32_t)cx - 58, (int32_t)cy - 58, (int32_t)cx + 58, (int32_t)cy + 58 };
    lv_draw_rect(layer, &rd, &core);
}

static void on_submode_clicked(lv_event_t *e)
{
    (void)e;
    s_hourglass_mode = !s_hourglass_mode;
    if (s_hourglass_mode) reset_hourglass();
    ui_label_set_text_if_changed(s_ui.submode_lbl, s_hourglass_mode ? "MONO-BOT" : "HOURGLASS");
    lv_obj_invalidate(s_ui.top_canvas);
}

static void on_top_tapped(lv_event_t *e)
{
    lv_indev_t *indev = lv_indev_active();
    if (s_hourglass_mode) {
        reset_hourglass();
        lv_obj_invalidate(s_ui.top_canvas);
        return;
    }
    lv_point_t pt = { 188, 120 };
    if (indev != NULL) lv_indev_get_point(indev, &pt);
    lv_area_t c;
    lv_obj_get_coords(s_ui.top_canvas, &c);
    float gx = ((float)(pt.x - c.x1 - 6)) / (float)CELL_P;
    float gy = ((float)(pt.y - c.y1 - 12)) / (float)CELL_P;
    if (gx < 2.0f) gx = 2.0f;
    if (gx > (float)(GRID_W - 3)) gx = (float)(GRID_W - 3);
    if (gy < 2.0f) gy = 2.0f;
    if (gy > 36.0f) gy = 36.0f;

    s_treat_active = true;
    s_treat_x = gx;
    s_treat_y = gy;
    s_treat_vy = 0.0f;
    s_napping = false;
    s_nap_t = 0.0f;
    spawn_sparks(gx, gy, true);
}

static void on_react_tapped(lv_event_t *e)
{
    (void)e;
    lv_indev_t *indev = lv_indev_active();
    lv_point_t pt = { 188, 325 };
    if (indev != NULL) lv_indev_get_point(indev, &pt);
    lv_area_t c;
    lv_obj_get_coords(s_ui.react_canvas, &c);
    s_shock_x = (float)(pt.x - c.x1);
    s_shock_y = (float)(pt.y - c.y1);
    s_shock_r = 12.0f;

    for (int i = 0; i < REACT_PART_N; i++) {
        const float dx = s_react[i].x - s_shock_x;
        const float dy = s_react[i].y - s_shock_y;
        const float d = sqrtf(dx * dx + dy * dy) + 1.0f;
        const float imp = 280.0f / (1.0f + d * 0.02f);
        s_react[i].vx += (dx / d) * imp;
        s_react[i].vy += (dy / d) * imp;
    }
}

void mode_life_create(lv_obj_t *parent)
{
    init_sim_once();
    memset(&s_ui, 0, sizeof(s_ui));
    s_ui.accent = UI_COLOR_RED;
    s_ui.last_cfg_ver = UINT32_MAX;

    lv_obj_set_style_bg_color(parent, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(parent, LV_OPA_COVER, 0);
    lv_obj_set_style_pad_all(parent, 0, 0);
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLLABLE);

    // ======================== 01 THERMAL OBSERVATORY (y: 26..860) ========================
    s_ui.idx_lbls[0] = ui_create_label(parent, "01", &lv_font_montserrat_14, UI_COLOR_RED, 1);
    lv_obj_set_pos(s_ui.idx_lbls[0], LIFE_MX, 26);

    lv_obj_t *hl = ui_create_label(parent, "OBSERVATORY // MONO-BOT", &lv_font_montserrat_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(hl, LIFE_MX + 30, 26);

    s_ui.submode_btn = lv_button_create(parent);
    lv_obj_set_size(s_ui.submode_btn, 108, 28);
    lv_obj_align(s_ui.submode_btn, LV_ALIGN_TOP_RIGHT, -LIFE_MX, 20);
    lv_obj_set_style_radius(s_ui.submode_btn, 4, 0);
    lv_obj_set_style_bg_color(s_ui.submode_btn, UI_COLOR_BG, 0);
    lv_obj_set_style_border_width(s_ui.submode_btn, 1, 0);
    lv_obj_set_style_border_color(s_ui.submode_btn, UI_COLOR_RULE, 0);
    lv_obj_set_style_shadow_width(s_ui.submode_btn, 0, 0);
    lv_obj_add_event_cb(s_ui.submode_btn, on_submode_clicked, LV_EVENT_CLICKED, NULL);
    s_ui.submode_lbl = ui_create_label(s_ui.submode_btn, s_hourglass_mode ? "MONO-BOT" : "HOURGLASS",
                                       &lv_font_montserrat_14, UI_COLOR_SILVER, 1);
    lv_obj_center(s_ui.submode_lbl);

    s_ui.top_canvas = lv_obj_create(parent);
    lv_obj_set_pos(s_ui.top_canvas, LIFE_MX, 70);
    lv_obj_set_size(s_ui.top_canvas, TOP_W, TOP_H);
    lv_obj_set_style_bg_opa(s_ui.top_canvas, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(s_ui.top_canvas, 0, 0);
    lv_obj_set_style_pad_all(s_ui.top_canvas, 0, 0);
    lv_obj_clear_flag(s_ui.top_canvas, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(s_ui.top_canvas, LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(s_ui.top_canvas, on_top_canvas_draw, LV_EVENT_DRAW_POST, NULL);
    lv_obj_add_event_cb(s_ui.top_canvas, on_top_tapped, LV_EVENT_CLICKED, NULL);

    // 无边框 Habitat 状态条（y: 770..842）
    s_ui.mood_lbl = ui_create_label(parent, "HABITAT // CHILL", &lv_font_montserrat_14, UI_COLOR_WHITE, 2);
    lv_obj_set_pos(s_ui.mood_lbl, LIFE_MX, 770);

    s_ui.load_lbl = ui_create_label(parent, "24% LOAD", &lv_font_montserrat_14, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.load_lbl, LV_ALIGN_TOP_RIGHT, -LIFE_MX, 770);

    lv_obj_t *cbar_bg = lv_obj_create(parent);
    lv_obj_set_pos(cbar_bg, LIFE_MX, 808);
    lv_obj_set_size(cbar_bg, LIFE_INNER_W, 6);
    lv_obj_set_style_bg_color(cbar_bg, UI_COLOR_TRACK, 0);
    lv_obj_set_style_bg_opa(cbar_bg, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(cbar_bg, 0, 0);
    lv_obj_set_style_radius(cbar_bg, 3, 0);
    lv_obj_set_style_pad_all(cbar_bg, 0, 0);
    lv_obj_clear_flag(cbar_bg, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);

    s_ui.comfort_bar = lv_obj_create(cbar_bg);
    lv_obj_set_pos(s_ui.comfort_bar, 0, 0);
    lv_obj_set_size(s_ui.comfort_bar, 80, 6);
    lv_obj_set_style_bg_color(s_ui.comfort_bar, UI_COLOR_RED, 0);
    lv_obj_set_style_bg_opa(s_ui.comfort_bar, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_ui.comfort_bar, 0, 0);
    lv_obj_set_style_radius(s_ui.comfort_bar, 3, 0);

    ui_create_hairline(parent, LIFE_MX, 860, LIFE_INNER_W, UI_COLOR_RULE);

    // ======================== 02 POLAR ORBITAL WATTAGE CORE (y: 888..1658) ========================
    s_ui.idx_lbls[1] = ui_create_label(parent, "02", &lv_font_montserrat_14, UI_COLOR_RED, 1);
    lv_obj_set_pos(s_ui.idx_lbls[1], LIFE_MX, 888);

    lv_obj_t *rk = ui_create_label(parent, "WATTAGE CORE // POLAR", &lv_font_montserrat_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(rk, LIFE_MX + 30, 888);

    lv_obj_t *rtip = ui_create_label(parent, "TAP SHOCKWAVE", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_align(rtip, LV_ALIGN_TOP_RIGHT, -LIFE_MX, 888);

    s_ui.react_canvas = lv_obj_create(parent);
    lv_obj_set_pos(s_ui.react_canvas, LIFE_MX, 955);
    lv_obj_set_size(s_ui.react_canvas, REACT_W, REACT_H);
    lv_obj_set_style_bg_opa(s_ui.react_canvas, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(s_ui.react_canvas, 0, 0);
    lv_obj_set_style_pad_all(s_ui.react_canvas, 0, 0);
    lv_obj_clear_flag(s_ui.react_canvas, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(s_ui.react_canvas, LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(s_ui.react_canvas, on_react_canvas_draw, LV_EVENT_DRAW_POST, NULL);
    lv_obj_add_event_cb(s_ui.react_canvas, on_react_tapped, LV_EVENT_CLICKED, NULL);

    lv_obj_t *d0 = ui_create_label(s_ui.react_canvas, "000", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_align(d0, LV_ALIGN_CENTER, 0, -196);
    lv_obj_t *d180 = ui_create_label(s_ui.react_canvas, "180", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_align(d180, LV_ALIGN_CENTER, 0, 196);

    s_ui.core_w_lbl = ui_create_label(s_ui.react_canvas, "90", &font_monolith_44, UI_COLOR_WHITE, 0);
    lv_obj_align(s_ui.core_w_lbl, LV_ALIGN_CENTER, 0, -10);
    s_ui.core_unit_lbl = ui_create_label(s_ui.react_canvas, "WATTS", &lv_font_montserrat_14, UI_COLOR_RED, 2);
    lv_obj_align(s_ui.core_unit_lbl, LV_ALIGN_CENTER, 0, 26);

    // ======================== 03 BORDERLESS SWISS TELEMETRY FOOTER ========================
    ui_create_hairline(parent, LIFE_MX, 1680, LIFE_INNER_W, UI_COLOR_RULE);
    lv_obj_t *fc_k = ui_create_label(parent, "CPU", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(fc_k, LIFE_MX, 1702);
    s_ui.foot_cpu = ui_create_label(parent, "--C", &lv_font_montserrat_28, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_ui.foot_cpu, LIFE_MX, 1728);

    lv_obj_t *v1 = lv_obj_create(parent);
    lv_obj_set_pos(v1, LIFE_MX + 124, 1706);
    lv_obj_set_size(v1, 1, 56);
    lv_obj_set_style_bg_color(v1, UI_COLOR_RULE_DIM, 0);
    lv_obj_set_style_bg_opa(v1, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(v1, 0, 0);

    lv_obj_t *fg_k = ui_create_label(parent, "GPU", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(fg_k, LIFE_MX + 140, 1702);
    s_ui.foot_gpu = ui_create_label(parent, "--C", &lv_font_montserrat_28, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_ui.foot_gpu, LIFE_MX + 140, 1728);

    lv_obj_t *v2 = lv_obj_create(parent);
    lv_obj_set_pos(v2, LIFE_MX + 258, 1706);
    lv_obj_set_size(v2, 1, 56);
    lv_obj_set_style_bg_color(v2, UI_COLOR_RULE_DIM, 0);
    lv_obj_set_style_bg_opa(v2, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(v2, 0, 0);

    lv_obj_t *fp_k = ui_create_label(parent, "PACKAGE", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(fp_k, LIFE_MX + 274, 1702);
    s_ui.foot_pwr = ui_create_label(parent, "---", &lv_font_montserrat_28, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_ui.foot_pwr, LIFE_MX + 274, 1728);
    s_ui.foot_w_unit = ui_create_label(parent, "W", &lv_font_montserrat_14, UI_COLOR_RED, 0);
    lv_obj_set_pos(s_ui.foot_w_unit, LIFE_MX + 344, 1742);
}

void mode_life_tick(float dt_sec, const telemetry_snapshot_t *tel)
{
    if (!s_inited_sim || tel == NULL) return;
    if (dt_sec <= 0.0f || dt_sec > 0.1f) dt_sec = 0.0167f;

    s_sim_t += dt_sec;
    const float max_t = (tel->smooth.cpu_temp > tel->smooth.gpu_temp)
                            ? tel->smooth.cpu_temp
                            : tel->smooth.gpu_temp;
    s_last_max_t = max_t;
    const float alert_t = (float)((tel->cpu_alert_c < tel->gpu_alert_c) ? tel->cpu_alert_c : tel->gpu_alert_c);
    s_last_power_w = tel->smooth.cpu_power_w + tel->smooth.gpu_power_w;

    if (max_t >= alert_t) s_mood = MOOD_ALERT;
    else if (max_t >= 72.0f) s_mood = MOOD_HOT;
    else if (max_t >= 52.0f || s_last_power_w >= 120.0f) s_mood = MOOD_ACTIVE;
    else s_mood = MOOD_CHILL;

    // 1. 沙漏物理或 MONO-BOT 60Hz 状态机
    if (s_hourglass_mode) {
        s_sand_flipped_t += dt_sec;
        const float grav = 160.0f + s_last_power_w * 0.9f;
        const float cx = (float)TOP_W * 0.5f;
        const float mid_y = (float)TOP_H * 0.5f;
        int settled = 0;
        for (int i = 0; i < SAND_PART_N; i++) {
            s_sand[i].vy += grav * dt_sec;
            if (s_sand[i].vy > 260.0f) s_sand[i].vy = 260.0f;
            s_sand[i].x += s_sand[i].vx * dt_sec;
            s_sand[i].y += s_sand[i].vy * dt_sec;
            s_sand[i].vx *= 0.97f;
            const float dist_mid = fabsf(s_sand[i].y - mid_y);
            const float half_w = 10.0f + (dist_mid / (mid_y - 52.0f)) * 124.0f;
            if (s_sand[i].x < cx - half_w) {
                s_sand[i].x = cx - half_w;
                s_sand[i].vx = fabsf(s_sand[i].vx) * 0.4f + 8.0f;
            } else if (s_sand[i].x > cx + half_w) {
                s_sand[i].x = cx + half_w;
                s_sand[i].vx = -fabsf(s_sand[i].vx) * 0.4f - 8.0f;
            }
            const float floor_lim = (float)TOP_H - 56.0f - (float)(i % 10) * 7.5f;
            if (s_sand[i].y >= floor_lim) {
                s_sand[i].y = floor_lim;
                s_sand[i].vy = 0.0f;
                settled++;
            }
        }
        if (settled >= SAND_PART_N - 4 && s_sand_flipped_t > 5.0f) reset_hourglass();
    } else {
        s_blink_t += dt_sec;
        if (s_blink_t > 3.6f) s_blink_t = 0.0f;
        if (s_happy_t > 0.0f) s_happy_t -= dt_sec;

        if (s_treat_active) {
            s_treat_vy += 32.0f * dt_sec;
            s_treat_y += s_treat_vy * dt_sec;
            if (s_treat_y >= 40.0f) {
                s_treat_y = 40.0f;
                s_treat_vy = 0.0f;
            }
            const float dx = s_treat_x - s_pet_x;
            s_pet_vx = (dx > 0.3f) ? 8.5f : ((dx < -0.3f) ? -8.5f : 0.0f);
            s_pet_right = (dx >= 0.0f);
            if (fabsf(dx) < 2.2f && s_treat_y >= 36.0f) {
                s_treat_active = false;
                s_happy_t = 2.4f;
                s_pet_vy = -12.5f;
                spawn_sparks(s_pet_x, s_pet_y - 3.0f, true);
            }
        } else {
            if (s_mood == MOOD_CHILL) {
                s_nap_t += dt_sec;
                if (s_nap_t > 12.0f) s_napping = true;
            } else {
                s_nap_t = 0.0f;
                s_napping = false;
            }
            if (s_napping) {
                s_pet_vx = 0.0f;
            } else {
                const float spd = (s_mood == MOOD_ALERT) ? 10.0f : ((s_mood == MOOD_HOT) ? 6.5f : 3.8f);
                if (fabsf(s_pet_vx) < 0.5f) s_pet_vx = s_pet_right ? spd : -spd;
                else s_pet_vx = (s_pet_vx > 0.0f) ? spd : -spd;
                if (s_pet_y >= 40.0f && rng_f() < dt_sec * (s_mood == MOOD_ALERT ? 1.8f : 0.25f)) {
                    s_pet_vy = -11.5f;
                }
            }
        }

        s_pet_x += s_pet_vx * dt_sec;
        if (s_pet_x < 5.0f) { s_pet_x = 5.0f; s_pet_vx = fabsf(s_pet_vx); s_pet_right = true; }
        else if (s_pet_x > (float)(GRID_W - 6)) { s_pet_x = (float)(GRID_W - 6); s_pet_vx = -fabsf(s_pet_vx); s_pet_right = false; }

        s_pet_vy += 32.0f * dt_sec;
        s_pet_y += s_pet_vy * dt_sec;
        if (s_pet_y >= 40.0f) { s_pet_y = 40.0f; s_pet_vy = 0.0f; }

        for (int i = 0; i < SPARK_N; i++) {
            if (s_sparks[i].life > 0.0f) {
                s_sparks[i].life -= dt_sec;
                s_sparks[i].vy += 18.0f * dt_sec;
                s_sparks[i].x += s_sparks[i].vx * dt_sec;
                s_sparks[i].y += s_sparks[i].vy * dt_sec;
            }
        }
    }

    // 2. 极坐标功耗轨道粒子物理
    if (s_shock_r < 220.0f) s_shock_r += 420.0f * dt_sec;
    const float cx = (float)REACT_W * 0.5f;
    const float cy = (float)REACT_H * 0.5f;
    const float p_norm = s_last_power_w / 320.0f;
    const float target_spd = 42.0f + (p_norm > 1.5f ? 1.5f : p_norm) * 165.0f;

    for (int i = 0; i < REACT_PART_N; i++) {
        const float dx = s_react[i].x - cx;
        const float dy = s_react[i].y - cy;
        const float dist = sqrtf(dx * dx + dy * dy) + 0.01f;
        // 向心轨道弹簧 + 切向旋涡推进
        const float target_r = 78.0f + (float)((i * 29) % 90);
        const float pull = (target_r - dist) * 1.6f;
        s_react[i].vx += ((dx / dist) * pull - (dy / dist) * (target_spd * 0.35f)) * dt_sec;
        s_react[i].vy += ((dy / dist) * pull + (dx / dist) * (target_spd * 0.35f)) * dt_sec;

        const float spd = sqrtf(s_react[i].vx * s_react[i].vx + s_react[i].vy * s_react[i].vy) + 0.01f;
        const float desired = target_spd * (s_react[i].hot ? 1.25f : 0.88f);
        const float blend = 1.0f + (desired / spd - 1.0f) * (2.5f * dt_sec);
        s_react[i].vx *= blend;
        s_react[i].vy *= blend;

        s_react[i].x += s_react[i].vx * dt_sec;
        s_react[i].y += s_react[i].vy * dt_sec;

        if (s_react[i].x < 10.0f) { s_react[i].x = 10.0f; s_react[i].vx = fabsf(s_react[i].vx); }
        else if (s_react[i].x > (float)(REACT_W - 10)) { s_react[i].x = (float)(REACT_W - 10); s_react[i].vx = -fabsf(s_react[i].vx); }
        if (s_react[i].y < 10.0f) { s_react[i].y = 10.0f; s_react[i].vy = fabsf(s_react[i].vy); }
        else if (s_react[i].y > (float)(REACT_H - 10)) { s_react[i].y = (float)(REACT_H - 10); s_react[i].vy = -fabsf(s_react[i].vy); }
    }
}

void mode_life_update(const telemetry_snapshot_t *tel)
{
    if (tel == NULL || s_ui.top_canvas == NULL) return;

    const lv_color_t accent = ui_accent_color(tel->accent_rgb);
    if (tel->config_version != s_ui.last_cfg_ver) {
        s_ui.last_cfg_ver = tel->config_version;
        s_ui.accent = accent;
        ui_set_text_color_if_changed(s_ui.idx_lbls[0], accent);
        ui_set_text_color_if_changed(s_ui.idx_lbls[1], accent);
        ui_set_text_color_if_changed(s_ui.core_unit_lbl, accent);
        ui_set_text_color_if_changed(s_ui.foot_w_unit, accent);
    }

    lv_obj_invalidate(s_ui.top_canvas);
    lv_obj_invalidate(s_ui.react_canvas);

    const char *m_txt = "HABITAT // CHILL";
    lv_color_t m_col = UI_COLOR_WHITE;
    if (s_mood == MOOD_ALERT) { m_txt = "HABITAT // THERMAL ALERT"; m_col = UI_COLOR_RED; }
    else if (s_mood == MOOD_HOT) { m_txt = "HABITAT // SWEATING"; m_col = accent; }
    else if (s_mood == MOOD_ACTIVE) { m_txt = "HABITAT // ACTIVE"; m_col = UI_COLOR_WHITE; }
    ui_label_set_text_if_changed(s_ui.mood_lbl, m_txt);
    ui_set_text_color_if_changed(s_ui.mood_lbl, m_col);

    const float p_frac = s_last_power_w / 380.0f;
    const float cl = p_frac < 0.05f ? 0.05f : (p_frac > 1.0f ? 1.0f : p_frac);
    ui_set_bar_if_changed(s_ui.comfort_bar, (int32_t)lroundf(cl * (float)LIFE_INNER_W),
                          (s_mood == MOOD_ALERT) ? UI_COLOR_RED : accent);

    char lbuf[20], wbuf[12], cbuf[12], gbuf[12];
    snprintf(lbuf, sizeof(lbuf), "%d%% LOAD", (int)lroundf(cl * 100.0f));
    ui_label_set_text_if_changed(s_ui.load_lbl, lbuf);

    snprintf(wbuf, sizeof(wbuf), "%d", (int)lroundf(s_last_power_w));
    ui_label_set_text_if_changed(s_ui.core_w_lbl, wbuf);
    ui_label_set_text_if_changed(s_ui.foot_pwr, wbuf);

    snprintf(cbuf, sizeof(cbuf), "%dC", (int)lroundf(tel->smooth.cpu_temp));
    snprintf(gbuf, sizeof(gbuf), "%dC", (int)lroundf(tel->smooth.gpu_temp));
    ui_label_set_text_if_changed(s_ui.foot_cpu, cbuf);
    ui_label_set_text_if_changed(s_ui.foot_gpu, gbuf);
    ui_set_text_color_if_changed(s_ui.foot_cpu, (tel->smooth.cpu_temp >= (float)tel->cpu_alert_c) ? UI_COLOR_RED : UI_COLOR_WHITE);
    ui_set_text_color_if_changed(s_ui.foot_gpu, (tel->smooth.gpu_temp >= (float)tel->gpu_alert_c) ? UI_COLOR_RED : UI_COLOR_WHITE);
}
