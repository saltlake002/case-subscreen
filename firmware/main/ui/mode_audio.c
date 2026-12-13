// -*- coding: utf-8 -*-
// 模态 02「AUD / Teenage Engineering × Braun Atelier 无卡片纯黑声学中控」
// 440x1844 瑞士网格无边框布局：
//   · 01 NOW PLAYING：236x236 唱片封套 + 右侧探出 33-RPM 黑胶碟 + 中日韩 DirectWrite/GDI 歌名位图 + 指针进度条
//   · 02 SPECTRUM：32 段专业录音棚 RTA 垂直色带柱（80% 以上信号红尖 + 悬浮重力峰值帽）
//   · 03 STEREO VU：博朗双声道精密水平光柱刻度条
//   · 04 TRANSPORT：精加工极细线切歌键 + 居中纯信号色圆盘播放/暂停键
//   · 05 MASTER GAIN：144px 瑞士大数字音量 + 博朗线性电位器推子

#include "mode_audio.h"
#include "core/gallery_store.h"
#include "ui_theme.h"

#include <math.h>
#include <stdio.h>
#include <string.h>

#include "esp_heap_caps.h"
#include "esp_timer.h"

#define AUD_MX       32
#define AUD_INNER_W  (UI_SCREEN_W - AUD_MX * 2) // 376px
#define SPEC_COLS    32
#define VU_SEGS      36

typedef struct {
    float bands[SPEC_COLS];
    float peaks[SPEC_COLS];
    lv_color_t accent;
} spec_draw_state_t;

typedef struct {
    uint8_t segs_l;
    uint8_t segs_r;
    uint8_t peak_l;
    uint8_t peak_r;
    lv_color_t accent;
} vu_draw_state_t;

typedef struct {
    lv_color_t accent;
} vinyl_draw_state_t;

typedef struct {
    mode_audio_action_fn_t on_action;

    lv_obj_t *idx_lbls[4];
    lv_obj_t *np_source_lbl;
    lv_obj_t *np_time_lbl;
    lv_obj_t *vinyl_obj;
    vinyl_draw_state_t vinyl_st;
    lv_obj_t *np_art_box;
    lv_obj_t *np_art_img;
    lv_obj_t *np_sleeve_bar;
    lv_obj_t *np_sleeve_dot;
    lv_obj_t *np_bmp_img;
    lv_obj_t *np_title_lbl;
    lv_obj_t *np_artist_lbl;
    lv_obj_t *np_prog_fill;
    lv_obj_t *np_prog_dot;

    lv_obj_t *hdr_right;
    lv_obj_t *spec_obj;
    spec_draw_state_t spec_st;

    lv_obj_t *vu_db_lbl;
    lv_obj_t *vu_obj;
    vu_draw_state_t vu_st;

    lv_obj_t *btn_prev;
    lv_obj_t *btn_play;
    lv_obj_t *btn_play_lbl;
    lv_obj_t *btn_next;

    lv_obj_t *vol_btn_mute;
    lv_obj_t *vol_mute_lbl;
    lv_obj_t *vol_val_lbl;
    lv_obj_t *vol_unit_lbl;
    lv_obj_t *vol_slider;
    bool vol_dragging;
    int64_t last_vol_tx_us;
    uint8_t last_sent_vol;

    uint32_t last_media_ver;
    uint32_t last_art_ver;
    uint32_t last_np_bmp_ver;
    uint32_t last_cfg_ver;
    bool last_playing;
    bool last_muted;
    uint8_t last_vol_pct;
} audio_ui_t;

static audio_ui_t s_ui = {0};

// 持久化 PSRAM 缓冲（跨主题重建零泄漏）
static uint8_t *s_art_rgb565 = NULL;
static size_t s_art_rgb565_cap = 0;
static uint8_t *s_art_jpg_tmp = NULL;
static lv_image_dsc_t s_art_dsc = {0};

static uint8_t *s_np_a8_buf = NULL;
static lv_image_dsc_t s_np_dsc = {0};

static void emit_action(const char *cmd)
{
    if (s_ui.on_action != NULL && cmd != NULL) {
        s_ui.on_action(cmd);
    }
}

static void on_vinyl_draw(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    vinyl_draw_state_t *st = (vinyl_draw_state_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t c;
    lv_obj_get_coords(obj, &c);
    const int32_t cx = c.x1 + 108;
    const int32_t cy = c.y1 + 108;

    lv_draw_arc_dsc_t ad;
    lv_draw_arc_dsc_init(&ad);
    ad.center.x = cx;
    ad.center.y = cy;
    ad.start_angle = 0;
    ad.end_angle = 360;

    // 外碟面与细纹沟槽
    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = LV_RADIUS_CIRCLE;
    rd.bg_opa = LV_OPA_COVER;
    rd.bg_color = UI_COLOR_SURFACE_HI;
    rd.border_width = 1;
    rd.border_color = UI_COLOR_RULE;
    lv_area_t disc = { cx - 108, cy - 108, cx + 108, cy + 108 };
    lv_draw_rect(layer, &rd, &disc);

    const int32_t grooves[4] = { 92, 78, 64, 50 };
    ad.width = 1;
    ad.color = UI_COLOR_RULE_DIM;
    for (int i = 0; i < 4; i++) {
        ad.radius = (uint16_t)grooves[i];
        lv_draw_arc(layer, &ad);
    }

    // 信号色黑胶圆标 + 中心轴孔
    rd.border_width = 0;
    rd.bg_color = st->accent;
    lv_area_t lbl = { cx - 34, cy - 34, cx + 34, cy + 34 };
    lv_draw_rect(layer, &rd, &lbl);

    rd.bg_color = UI_COLOR_BG;
    lv_area_t hole = { cx - 6, cy - 6, cx + 6, cy + 6 };
    lv_draw_rect(layer, &rd, &hole);
}

static void on_spec_draw(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    spec_draw_state_t *st = (spec_draw_state_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    const int32_t x0 = coords.x1;
    const int32_t y0 = coords.y1;
    const int32_t w = coords.x2 - coords.x1 + 1;
    const int32_t h = coords.y2 - coords.y1 + 1;
    const int32_t bot = y0 + h;

    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = 0;
    rd.bg_opa = LV_OPA_COVER;

    // 5 条极细录音棚分贝标尺线
    for (int g = 0; g <= 4; g++) {
        const int32_t gy = y0 + (h * g) / 4;
        rd.bg_color = (g == 4) ? UI_COLOR_RULE : UI_COLOR_RULE_DIM;
        lv_area_t ln = { x0, gy, x0 + w - 1, gy };
        lv_draw_rect(layer, &rd, &ln);
    }

    // 32 根精密垂直色带柱（0..78% 白/银，>78% 信号红尖 + 悬浮 3px 峰值帽）
    const float max_bh = (float)(h - 14);
    const float hot_h = max_bh * 0.78f;
    for (int col = 0; col < SPEC_COLS; col++) {
        const float lv = st->bands[col];
        const float pk = st->peaks[col];
        const int32_t bx = x0 + (col * w) / SPEC_COLS + 3;
        const int32_t bar_w = 6;

        int32_t bh = (int32_t)lroundf(lv * max_bh);
        if (bh < 2) bh = 2;
        const int32_t by = bot - bh;

        if ((float)bh > hot_h) {
            const int32_t hot_y = bot - (int32_t)lroundf(hot_h);
            rd.bg_color = UI_COLOR_WHITE;
            lv_area_t b_lo = { bx, hot_y, bx + bar_w - 1, bot - 1 };
            lv_draw_rect(layer, &rd, &b_lo);

            rd.bg_color = st->accent;
            lv_area_t b_hi = { bx, by, bx + bar_w - 1, hot_y - 1 };
            lv_draw_rect(layer, &rd, &b_hi);
        } else {
            rd.bg_color = (lv >= 0.48f) ? UI_COLOR_WHITE : UI_COLOR_SILVER;
            lv_area_t b_all = { bx, by, bx + bar_w - 1, bot - 1 };
            lv_draw_rect(layer, &rd, &b_all);
        }

        if (pk > 0.05f) {
            int32_t py = bot - (int32_t)lroundf(pk * max_bh) - 8;
            if (py < y0) py = y0;
            rd.bg_color = st->accent;
            lv_area_t cap = { bx, py, bx + bar_w - 1, py + 2 };
            lv_draw_rect(layer, &rd, &cap);
        }
    }
}

static void on_vu_draw(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    vu_draw_state_t *st = (vu_draw_state_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    const int32_t x0 = coords.x1 + 28;
    const int32_t y_l = coords.y1;
    const int32_t y_r = coords.y1 + 50;

    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = 0;
    rd.bg_opa = LV_OPA_COVER;

    const uint8_t segs[2] = { st->segs_l, st->segs_r };
    const uint8_t peaks[2] = { st->peak_l, st->peak_r };
    const int32_t ys[2] = { y_l, y_r };

    for (int ch = 0; ch < 2; ch++) {
        for (int i = 0; i < VU_SEGS; i++) {
            const int32_t bx = x0 + (i * 348) / VU_SEGS;
            const bool lit = (i < segs[ch]);
            const bool is_pk = (peaks[ch] > 0 && i == (int)peaks[ch] - 1);

            if (is_pk) {
                rd.bg_color = st->accent;
            } else if (!lit) {
                rd.bg_color = UI_COLOR_TRACK;
            } else if (i >= 28) {
                rd.bg_color = st->accent;
            } else if (i >= 20) {
                rd.bg_color = UI_COLOR_WHITE;
            } else {
                rd.bg_color = UI_COLOR_SILVER;
            }
            lv_area_t r = { bx, ys[ch], bx + 4, ys[ch] + 25 };
            lv_draw_rect(layer, &rd, &r);
        }
    }
}

static void on_fader_ticks_draw(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    lv_layer_t *layer = lv_event_get_layer(e);
    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    const int32_t x0 = coords.x1;
    const int32_t y0 = coords.y1;
    const int32_t w = coords.x2 - coords.x1;

    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = 0;
    rd.bg_opa = LV_OPA_COVER;

    for (int i = 0; i <= 20; i++) {
        const bool major = (i % 5 == 0);
        const int32_t tx = x0 + (w * i) / 20;
        rd.bg_color = major ? UI_COLOR_SILVER : UI_COLOR_RULE;
        lv_area_t r = { tx, y0, tx + (major ? 1 : 0), y0 + (major ? 11 : 5) };
        lv_draw_rect(layer, &rd, &r);
    }
}

static void on_btn_prev(lv_event_t *e) { (void)e; emit_action("MEDIA_PREV"); }
static void on_btn_next(lv_event_t *e) { (void)e; emit_action("MEDIA_NEXT"); }
static void on_btn_play(lv_event_t *e)
{
    (void)e;
    audio_store_toggle_local_play();
    emit_action("MEDIA_PLAY_PAUSE");
}
static void on_btn_mute(lv_event_t *e)
{
    (void)e;
    audio_store_toggle_local_mute();
    emit_action("VOL_MUTE");
}

static void on_vol_slider_event(lv_event_t *e)
{
    const lv_event_code_t code = lv_event_get_code(e);
    lv_obj_t *sl = lv_event_get_target(e);
    const int32_t val = lv_slider_get_value(sl);
    const uint8_t pct = (uint8_t)(val < 0 ? 0 : (val > 100 ? 100 : val));

    if (code == LV_EVENT_PRESSED) {
        s_ui.vol_dragging = true;
    } else if (code == LV_EVENT_RELEASED || code == LV_EVENT_PRESS_LOST) {
        s_ui.vol_dragging = false;
        audio_store_set_local_volume(pct);
        char cmd[24];
        snprintf(cmd, sizeof(cmd), "VOL_SET,%u", (unsigned)pct);
        emit_action(cmd);
        s_ui.last_sent_vol = pct;
        return;
    }

    if (code == LV_EVENT_VALUE_CHANGED) {
        audio_store_set_local_volume(pct);
        char buf[12];
        snprintf(buf, sizeof(buf), "%u", (unsigned)pct);
        ui_label_set_text_if_changed(s_ui.vol_val_lbl, buf);
        ui_label_set_text_if_changed(s_ui.vol_unit_lbl, "%");
        ui_set_text_color_if_changed(s_ui.vol_val_lbl, UI_COLOR_WHITE);

        const int64_t now = esp_timer_get_time();
        if (pct != s_ui.last_sent_vol && (now - s_ui.last_vol_tx_us) >= 45000LL) {
            s_ui.last_vol_tx_us = now;
            s_ui.last_sent_vol = pct;
            char cmd[24];
            snprintf(cmd, sizeof(cmd), "VOL_SET,%u", (unsigned)pct);
            emit_action(cmd);
        }
    }
}

static void format_mmss(uint32_t sec, char *buf, size_t sz)
{
    if (sec >= 3600U) {
        snprintf(buf, sz, "%lu:%02lu:%02lu",
                 (unsigned long)(sec / 3600U),
                 (unsigned long)((sec % 3600U) / 60U),
                 (unsigned long)(sec % 60U));
    } else {
        snprintf(buf, sz, "%02lu:%02lu",
                 (unsigned long)(sec / 60U),
                 (unsigned long)(sec % 60U));
    }
}

void mode_audio_create(lv_obj_t *parent, mode_audio_action_fn_t on_action)
{
    memset(&s_ui, 0, sizeof(s_ui));
    s_ui.on_action = on_action;
    s_ui.last_media_ver = UINT32_MAX;
    s_ui.last_art_ver = UINT32_MAX;
    s_ui.last_np_bmp_ver = UINT32_MAX;
    s_ui.last_cfg_ver = UINT32_MAX;
    s_ui.last_vol_pct = 255;

    lv_obj_set_style_bg_color(parent, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(parent, LV_OPA_COVER, 0);
    lv_obj_set_style_pad_all(parent, 0, 0);
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLLABLE);

    // ======================== 01 VINYL SLEEVE & NOW PLAYING (y: 26..472) ========================
    s_ui.idx_lbls[0] = ui_create_label(parent, "01", &lv_font_montserrat_14, UI_COLOR_RED, 1);
    lv_obj_set_pos(s_ui.idx_lbls[0], AUD_MX, 26);

    s_ui.np_source_lbl = ui_create_label(parent, "NOW PLAYING // WASAPI", &lv_font_montserrat_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(s_ui.np_source_lbl, AUD_MX + 30, 26);

    s_ui.np_time_lbl = ui_create_label(parent, "--:-- / --:--", &lv_font_montserrat_14, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.np_time_lbl, LV_ALIGN_TOP_RIGHT, -AUD_MX, 26);

    // 右侧探出的 33-RPM 黑胶唱片（在封套底层）
    s_ui.vinyl_st.accent = UI_COLOR_RED;
    s_ui.vinyl_obj = lv_obj_create(parent);
    lv_obj_set_pos(s_ui.vinyl_obj, AUD_MX + 160, 80);
    lv_obj_set_size(s_ui.vinyl_obj, 216, 216);
    lv_obj_set_style_bg_opa(s_ui.vinyl_obj, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(s_ui.vinyl_obj, 0, 0);
    lv_obj_set_style_pad_all(s_ui.vinyl_obj, 0, 0);
    lv_obj_clear_flag(s_ui.vinyl_obj, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(s_ui.vinyl_obj, on_vinyl_draw, LV_EVENT_DRAW_POST, &s_ui.vinyl_st);

    // 左侧 236x236 锐角唱片封套
    s_ui.np_art_box = lv_obj_create(parent);
    lv_obj_set_pos(s_ui.np_art_box, AUD_MX, 70);
    lv_obj_set_size(s_ui.np_art_box, 236, 236);
    lv_obj_set_style_bg_color(s_ui.np_art_box, UI_COLOR_SURFACE, 0);
    lv_obj_set_style_bg_opa(s_ui.np_art_box, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_ui.np_art_box, 1, 0);
    lv_obj_set_style_border_color(s_ui.np_art_box, UI_COLOR_RULE, 0);
    lv_obj_set_style_radius(s_ui.np_art_box, 4, 0);
    lv_obj_set_style_pad_all(s_ui.np_art_box, 0, 0);
    lv_obj_set_style_clip_corner(s_ui.np_art_box, true, 0);
    lv_obj_clear_flag(s_ui.np_art_box, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    // 包豪斯几何封套占位
    s_ui.np_sleeve_bar = lv_obj_create(s_ui.np_art_box);
    lv_obj_set_pos(s_ui.np_sleeve_bar, 24, 24);
    lv_obj_set_size(s_ui.np_sleeve_bar, 44, 4);
    lv_obj_set_style_bg_color(s_ui.np_sleeve_bar, UI_COLOR_RED, 0);
    lv_obj_set_style_bg_opa(s_ui.np_sleeve_bar, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_ui.np_sleeve_bar, 0, 0);
    lv_obj_set_style_radius(s_ui.np_sleeve_bar, 0, 0);
    lv_obj_clear_flag(s_ui.np_sleeve_bar, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);

    lv_obj_t *ring = lv_obj_create(s_ui.np_art_box);
    lv_obj_set_size(ring, 120, 120);
    lv_obj_center(ring);
    lv_obj_set_style_radius(ring, LV_RADIUS_CIRCLE, 0);
    lv_obj_set_style_bg_opa(ring, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(ring, 2, 0);
    lv_obj_set_style_border_color(ring, UI_COLOR_RULE, 0);
    lv_obj_clear_flag(ring, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);

    s_ui.np_sleeve_dot = lv_obj_create(ring);
    lv_obj_set_size(s_ui.np_sleeve_dot, 32, 32);
    lv_obj_center(s_ui.np_sleeve_dot);
    lv_obj_set_style_radius(s_ui.np_sleeve_dot, LV_RADIUS_CIRCLE, 0);
    lv_obj_set_style_bg_color(s_ui.np_sleeve_dot, UI_COLOR_RED, 0);
    lv_obj_set_style_bg_opa(s_ui.np_sleeve_dot, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_ui.np_sleeve_dot, 0, 0);
    lv_obj_clear_flag(s_ui.np_sleeve_dot, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);

    s_ui.np_art_img = lv_image_create(s_ui.np_art_box);
    lv_obj_center(s_ui.np_art_img);
    lv_image_set_scale(s_ui.np_art_img, 420); // 144 -> 236 平滑铺满封套
    lv_obj_add_flag(s_ui.np_art_img, LV_OBJ_FLAG_HIDDEN);

    // 封套下方大字曲名 + 歌手（优先显示 CJK 抗锯齿位图）
    s_ui.np_bmp_img = lv_image_create(parent);
    lv_obj_set_pos(s_ui.np_bmp_img, AUD_MX, 330);
    lv_obj_set_style_image_recolor(s_ui.np_bmp_img, UI_COLOR_WHITE, 0);
    lv_obj_set_style_image_recolor_opa(s_ui.np_bmp_img, LV_OPA_COVER, 0);
    lv_obj_add_flag(s_ui.np_bmp_img, LV_OBJ_FLAG_HIDDEN);

    s_ui.np_title_lbl = ui_create_label(parent, "AUDIO STANDBY", &lv_font_montserrat_28, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(s_ui.np_title_lbl, AUD_MX, 334);
    lv_obj_set_width(s_ui.np_title_lbl, AUD_INNER_W);
    lv_label_set_long_mode(s_ui.np_title_lbl, LV_LABEL_LONG_SCROLL_CIRCULAR);

    s_ui.np_artist_lbl = ui_create_label(parent, "PLAY MEDIA ON PC", &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_set_pos(s_ui.np_artist_lbl, AUD_MX, 378);
    lv_obj_set_width(s_ui.np_artist_lbl, AUD_INNER_W);
    lv_label_set_long_mode(s_ui.np_artist_lbl, LV_LABEL_LONG_DOT);

    // 极细 3px 指针进度条 + 信号色圆点
    lv_obj_t *prog_track = lv_obj_create(parent);
    lv_obj_set_pos(prog_track, AUD_MX, 434);
    lv_obj_set_size(prog_track, AUD_INNER_W, 3);
    lv_obj_set_style_bg_color(prog_track, UI_COLOR_TRACK, 0);
    lv_obj_set_style_bg_opa(prog_track, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(prog_track, 0, 0);
    lv_obj_set_style_radius(prog_track, 0, 0);
    lv_obj_set_style_pad_all(prog_track, 0, 0);
    lv_obj_clear_flag(prog_track, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    s_ui.np_prog_fill = lv_obj_create(prog_track);
    lv_obj_set_pos(s_ui.np_prog_fill, 0, 0);
    lv_obj_set_size(s_ui.np_prog_fill, 0, 3);
    lv_obj_set_style_bg_color(s_ui.np_prog_fill, UI_COLOR_RED, 0);
    lv_obj_set_style_bg_opa(s_ui.np_prog_fill, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_ui.np_prog_fill, 0, 0);

    s_ui.np_prog_dot = lv_obj_create(parent);
    lv_obj_set_pos(s_ui.np_prog_dot, AUD_MX - 4, 431);
    lv_obj_set_size(s_ui.np_prog_dot, 9, 9);
    lv_obj_set_style_radius(s_ui.np_prog_dot, LV_RADIUS_CIRCLE, 0);
    lv_obj_set_style_bg_color(s_ui.np_prog_dot, UI_COLOR_RED, 0);
    lv_obj_set_style_bg_opa(s_ui.np_prog_dot, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_ui.np_prog_dot, 0, 0);
    lv_obj_clear_flag(s_ui.np_prog_dot, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);

    ui_create_hairline(parent, AUD_MX, 472, AUD_INNER_W, UI_COLOR_RULE);

    // ======================== 02 PRECISION SPECTRAL RIBBON ANALYZER (y: 498..980) ========================
    s_ui.idx_lbls[1] = ui_create_label(parent, "02", &lv_font_montserrat_14, UI_COLOR_RED, 1);
    lv_obj_set_pos(s_ui.idx_lbls[1], AUD_MX, 498);

    lv_obj_t *sl = ui_create_label(parent, "SPECTRUM // 32-BAND FFT", &lv_font_montserrat_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(sl, AUD_MX + 30, 498);

    s_ui.hdr_right = ui_create_label(parent, "STANDBY", &lv_font_montserrat_14, UI_COLOR_DIM, 2);
    lv_obj_align(s_ui.hdr_right, LV_ALIGN_TOP_RIGHT, -AUD_MX, 498);

    s_ui.spec_st.accent = UI_COLOR_RED;
    s_ui.spec_obj = lv_obj_create(parent);
    lv_obj_set_pos(s_ui.spec_obj, AUD_MX, 548);
    lv_obj_set_size(s_ui.spec_obj, AUD_INNER_W, 376);
    lv_obj_set_style_bg_opa(s_ui.spec_obj, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(s_ui.spec_obj, 0, 0);
    lv_obj_set_style_pad_all(s_ui.spec_obj, 0, 0);
    lv_obj_clear_flag(s_ui.spec_obj, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(s_ui.spec_obj, on_spec_draw, LV_EVENT_DRAW_POST, &s_ui.spec_st);

    static const char *freq_marks[6] = { "32Hz", "125", "500", "2K", "8K", "16K" };
    static const int32_t freq_x[6] = { 0, 72, 148, 222, 290, 344 };
    for (int i = 0; i < 6; i++) {
        lv_obj_t *fl = ui_create_label(parent, freq_marks[i], &lv_font_montserrat_14, UI_COLOR_DIM, 1);
        lv_obj_set_pos(fl, AUD_MX + freq_x[i], 938);
    }

    ui_create_hairline(parent, AUD_MX, 980, AUD_INNER_W, UI_COLOR_RULE);

    // ======================== 03 BRAUN STEREO VU RAIL (y: 1006..1184) ========================
    s_ui.idx_lbls[2] = ui_create_label(parent, "03", &lv_font_montserrat_14, UI_COLOR_RED, 1);
    lv_obj_set_pos(s_ui.idx_lbls[2], AUD_MX, 1006);

    lv_obj_t *vk = ui_create_label(parent, "STEREO VU // -48 TO +3 DB", &lv_font_montserrat_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(vk, AUD_MX + 30, 1006);

    s_ui.vu_db_lbl = ui_create_label(parent, "-INF DB", &lv_font_montserrat_16, UI_COLOR_SILVER, 1);
    lv_obj_align(s_ui.vu_db_lbl, LV_ALIGN_TOP_RIGHT, -AUD_MX, 1004);

    lv_obj_t *ll = ui_create_label(parent, "L", &lv_font_montserrat_14, UI_COLOR_SILVER, 0);
    lv_obj_set_pos(ll, AUD_MX, 1055);
    lv_obj_t *rl = ui_create_label(parent, "R", &lv_font_montserrat_14, UI_COLOR_SILVER, 0);
    lv_obj_set_pos(rl, AUD_MX, 1105);

    s_ui.vu_st.accent = UI_COLOR_RED;
    s_ui.vu_obj = lv_obj_create(parent);
    lv_obj_set_pos(s_ui.vu_obj, AUD_MX, 1052);
    lv_obj_set_size(s_ui.vu_obj, AUD_INNER_W, 82);
    lv_obj_set_style_bg_opa(s_ui.vu_obj, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(s_ui.vu_obj, 0, 0);
    lv_obj_set_style_pad_all(s_ui.vu_obj, 0, 0);
    lv_obj_clear_flag(s_ui.vu_obj, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(s_ui.vu_obj, on_vu_draw, LV_EVENT_DRAW_POST, &s_ui.vu_st);

    lv_obj_t *dbs = ui_create_label(parent, "-40     -20     -12    -6   -3   0   +3", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_set_pos(dbs, AUD_MX + 28, 1142);

    ui_create_hairline(parent, AUD_MX, 1184, AUD_INNER_W, UI_COLOR_RULE);

    // ======================== 04 MACHINED TRANSPORT CONSOLE (y: 1216..1384) ========================
    s_ui.btn_prev = lv_button_create(parent);
    lv_obj_set_pos(s_ui.btn_prev, AUD_MX, 1246);
    lv_obj_set_size(s_ui.btn_prev, 108, 90);
    lv_obj_set_style_radius(s_ui.btn_prev, 8, 0);
    lv_obj_set_style_bg_color(s_ui.btn_prev, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_color(s_ui.btn_prev, UI_COLOR_TRACK, LV_STATE_PRESSED);
    lv_obj_set_style_border_width(s_ui.btn_prev, 1, 0);
    lv_obj_set_style_border_color(s_ui.btn_prev, UI_COLOR_RULE, 0);
    lv_obj_set_style_shadow_width(s_ui.btn_prev, 0, 0);
    lv_obj_add_event_cb(s_ui.btn_prev, on_btn_prev, LV_EVENT_CLICKED, NULL);
    lv_obj_t *pl = ui_create_label(s_ui.btn_prev, LV_SYMBOL_PREV, &lv_font_montserrat_28, UI_COLOR_WHITE, 0);
    lv_obj_center(pl);

    // 居中标志性纯信号色圆盘 PLAY/PAUSE 按钮（112x112 圆）
    s_ui.btn_play = lv_button_create(parent);
    lv_obj_set_pos(s_ui.btn_play, (UI_SCREEN_W - 112) / 2, 1235);
    lv_obj_set_size(s_ui.btn_play, 112, 112);
    lv_obj_set_style_radius(s_ui.btn_play, LV_RADIUS_CIRCLE, 0);
    lv_obj_set_style_bg_color(s_ui.btn_play, UI_COLOR_RED, 0);
    lv_obj_set_style_bg_opa(s_ui.btn_play, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_ui.btn_play, 0, 0);
    lv_obj_set_style_shadow_width(s_ui.btn_play, 0, 0);
    lv_obj_add_event_cb(s_ui.btn_play, on_btn_play, LV_EVENT_CLICKED, NULL);
    s_ui.btn_play_lbl = ui_create_label(s_ui.btn_play, LV_SYMBOL_PLAY, &lv_font_montserrat_36, lv_color_hex(0xFFFFFF), 0);
    lv_obj_center(s_ui.btn_play_lbl);

    s_ui.btn_next = lv_button_create(parent);
    lv_obj_set_pos(s_ui.btn_next, UI_SCREEN_W - AUD_MX - 108, 1246);
    lv_obj_set_size(s_ui.btn_next, 108, 90);
    lv_obj_set_style_radius(s_ui.btn_next, 8, 0);
    lv_obj_set_style_bg_color(s_ui.btn_next, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_color(s_ui.btn_next, UI_COLOR_TRACK, LV_STATE_PRESSED);
    lv_obj_set_style_border_width(s_ui.btn_next, 1, 0);
    lv_obj_set_style_border_color(s_ui.btn_next, UI_COLOR_RULE, 0);
    lv_obj_set_style_shadow_width(s_ui.btn_next, 0, 0);
    lv_obj_add_event_cb(s_ui.btn_next, on_btn_next, LV_EVENT_CLICKED, NULL);
    lv_obj_t *nl = ui_create_label(s_ui.btn_next, LV_SYMBOL_NEXT, &lv_font_montserrat_28, UI_COLOR_WHITE, 0);
    lv_obj_center(nl);

    ui_create_hairline(parent, AUD_MX, 1384, AUD_INNER_W, UI_COLOR_RULE);

    // ======================== 05 BRAUN MASTER GAIN POTENTIOMETER (y: 1412..1810) ========================
    s_ui.idx_lbls[3] = ui_create_label(parent, "04", &lv_font_montserrat_14, UI_COLOR_RED, 1);
    lv_obj_set_pos(s_ui.idx_lbls[3], AUD_MX, 1412);

    lv_obj_t *mk = ui_create_label(parent, "MASTER GAIN // CORE AUDIO", &lv_font_montserrat_14, UI_COLOR_MUTED, 2);
    lv_obj_set_pos(mk, AUD_MX + 30, 1412);

    s_ui.vol_btn_mute = lv_button_create(parent);
    lv_obj_set_pos(s_ui.vol_btn_mute, UI_SCREEN_W - AUD_MX - 88, 1404);
    lv_obj_set_size(s_ui.vol_btn_mute, 88, 32);
    lv_obj_set_style_radius(s_ui.vol_btn_mute, 4, 0);
    lv_obj_set_style_bg_color(s_ui.vol_btn_mute, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(s_ui.vol_btn_mute, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(s_ui.vol_btn_mute, 1, 0);
    lv_obj_set_style_border_color(s_ui.vol_btn_mute, UI_COLOR_RULE, 0);
    lv_obj_set_style_shadow_width(s_ui.vol_btn_mute, 0, 0);
    lv_obj_add_event_cb(s_ui.vol_btn_mute, on_btn_mute, LV_EVENT_CLICKED, NULL);
    s_ui.vol_mute_lbl = ui_create_label(s_ui.vol_btn_mute, "MUTE", &lv_font_montserrat_14, UI_COLOR_SILVER, 2);
    lv_obj_center(s_ui.vol_mute_lbl);

    // 144px 巨型瑞士音量主读数
    s_ui.vol_val_lbl = ui_create_label(parent, "50", &font_monolith_144, UI_COLOR_WHITE, 0);
    lv_obj_set_style_text_letter_space(s_ui.vol_val_lbl, -4, 0);
    lv_obj_set_pos(s_ui.vol_val_lbl, AUD_MX - 4, 1456);

    s_ui.vol_unit_lbl = ui_create_label(parent, "%", &lv_font_montserrat_28, UI_COLOR_RED, 0);
    lv_obj_set_pos(s_ui.vol_unit_lbl, AUD_MX + 220, 1556);

    // 博朗精密线性电位器推子
    s_ui.vol_slider = lv_slider_create(parent);
    lv_obj_set_pos(s_ui.vol_slider, AUD_MX, 1680);
    lv_obj_set_size(s_ui.vol_slider, AUD_INNER_W, 4);
    lv_slider_set_range(s_ui.vol_slider, 0, 100);
    lv_slider_set_value(s_ui.vol_slider, 50, LV_ANIM_OFF);
    lv_obj_clear_flag(s_ui.vol_slider, LV_OBJ_FLAG_SCROLL_CHAIN_HOR);
    lv_obj_set_ext_click_area(s_ui.vol_slider, 36);

    lv_obj_set_style_radius(s_ui.vol_slider, 0, LV_PART_MAIN);
    lv_obj_set_style_bg_color(s_ui.vol_slider, UI_COLOR_TRACK, LV_PART_MAIN);
    lv_obj_set_style_bg_opa(s_ui.vol_slider, LV_OPA_COVER, LV_PART_MAIN);

    lv_obj_set_style_radius(s_ui.vol_slider, 0, LV_PART_INDICATOR);
    lv_obj_set_style_bg_color(s_ui.vol_slider, UI_COLOR_RED, LV_PART_INDICATOR);
    lv_obj_set_style_bg_opa(s_ui.vol_slider, LV_OPA_COVER, LV_PART_INDICATOR);

    lv_obj_set_style_radius(s_ui.vol_slider, 2, LV_PART_KNOB);
    lv_obj_set_style_bg_color(s_ui.vol_slider, UI_COLOR_WHITE, LV_PART_KNOB);
    lv_obj_set_style_bg_opa(s_ui.vol_slider, LV_OPA_COVER, LV_PART_KNOB);
    lv_obj_set_style_border_width(s_ui.vol_slider, 2, LV_PART_KNOB);
    lv_obj_set_style_border_color(s_ui.vol_slider, UI_COLOR_RED, LV_PART_KNOB);
    lv_obj_set_style_pad_hor(s_ui.vol_slider, 4, LV_PART_KNOB);
    lv_obj_set_style_pad_ver(s_ui.vol_slider, 18, LV_PART_KNOB);

    lv_obj_add_event_cb(s_ui.vol_slider, on_vol_slider_event, LV_EVENT_PRESSED, NULL);
    lv_obj_add_event_cb(s_ui.vol_slider, on_vol_slider_event, LV_EVENT_VALUE_CHANGED, NULL);
    lv_obj_add_event_cb(s_ui.vol_slider, on_vol_slider_event, LV_EVENT_RELEASED, NULL);
    lv_obj_add_event_cb(s_ui.vol_slider, on_vol_slider_event, LV_EVENT_PRESS_LOST, NULL);

    lv_obj_t *ticks = lv_obj_create(parent);
    lv_obj_set_pos(ticks, AUD_MX, 1716);
    lv_obj_set_size(ticks, AUD_INNER_W, 14);
    lv_obj_set_style_bg_opa(ticks, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(ticks, 0, 0);
    lv_obj_set_style_pad_all(ticks, 0, 0);
    lv_obj_clear_flag(ticks, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(ticks, on_fader_ticks_draw, LV_EVENT_DRAW_POST, NULL);

    lv_obj_t *v0 = ui_create_label(parent, "0", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_set_pos(v0, AUD_MX, 1738);
    lv_obj_t *v50 = ui_create_label(parent, "50%", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_align(v50, LV_ALIGN_TOP_MID, 0, 1738);
    lv_obj_t *v100 = ui_create_label(parent, "100", &lv_font_montserrat_14, UI_COLOR_DIM, 1);
    lv_obj_align(v100, LV_ALIGN_TOP_RIGHT, -AUD_MX, 1738);
}

void mode_audio_update(const audio_snapshot_t *audio, const telemetry_snapshot_t *tel)
{
    if (audio == NULL || tel == NULL || s_ui.spec_obj == NULL) return;

    const lv_color_t accent = ui_accent_color(tel->accent_rgb);
    const bool cfg_changed = (tel->config_version != s_ui.last_cfg_ver);
    if (cfg_changed) {
        s_ui.last_cfg_ver = tel->config_version;
        s_ui.spec_st.accent = accent;
        s_ui.vu_st.accent = accent;
        s_ui.vinyl_st.accent = accent;
        for (int i = 0; i < 4; i++) {
            ui_set_text_color_if_changed(s_ui.idx_lbls[i], accent);
        }
        lv_obj_set_style_bg_color(s_ui.np_sleeve_bar, accent, 0);
        lv_obj_set_style_bg_color(s_ui.np_sleeve_dot, accent, 0);
        lv_obj_set_style_bg_color(s_ui.np_prog_dot, accent, 0);
        lv_obj_set_style_bg_color(s_ui.btn_play, accent, 0);
        lv_obj_set_style_image_recolor(s_ui.np_bmp_img, UI_COLOR_WHITE, 0);
        ui_set_text_color_if_changed(s_ui.vol_unit_lbl, accent);
        lv_obj_set_style_bg_color(s_ui.vol_slider, accent, LV_PART_INDICATOR);
        lv_obj_set_style_border_color(s_ui.vol_slider, accent, LV_PART_KNOB);
        lv_obj_invalidate(s_ui.vinyl_obj);
        lv_obj_invalidate(s_ui.spec_obj);
        lv_obj_invalidate(s_ui.vu_obj);
    }

    // 1. 32 段平滑 RTA 色带柱脏区更新
    bool spec_dirty = false;
    for (int i = 0; i < SPEC_COLS; i++) {
        if (fabsf(s_ui.spec_st.bands[i] - audio->bands[i]) > 0.008f ||
            fabsf(s_ui.spec_st.peaks[i] - audio->peaks[i]) > 0.008f) {
            s_ui.spec_st.bands[i] = audio->bands[i];
            s_ui.spec_st.peaks[i] = audio->peaks[i];
            spec_dirty = true;
        }
    }
    if (spec_dirty) lv_obj_invalidate(s_ui.spec_obj);

    // 2. 双声道 VU 电平表脏区更新
    const uint8_t sl = (uint8_t)lroundf(audio->vu_l * (float)VU_SEGS);
    const uint8_t sr = (uint8_t)lroundf(audio->vu_r * (float)VU_SEGS);
    const uint8_t pl = (audio->peak_l > 0.02f) ? (uint8_t)lroundf(audio->peak_l * (float)VU_SEGS) : 0U;
    const uint8_t pr = (audio->peak_r > 0.02f) ? (uint8_t)lroundf(audio->peak_r * (float)VU_SEGS) : 0U;
    if (s_ui.vu_st.segs_l != sl || s_ui.vu_st.segs_r != sr ||
        s_ui.vu_st.peak_l != pl || s_ui.vu_st.peak_r != pr) {
        s_ui.vu_st.segs_l = sl;
        s_ui.vu_st.segs_r = sr;
        s_ui.vu_st.peak_l = pl;
        s_ui.vu_st.peak_r = pr;
        lv_obj_invalidate(s_ui.vu_obj);

        const float pk_max = (audio->peak_l > audio->peak_r) ? audio->peak_l : audio->peak_r;
        char db_buf[20];
        if (pk_max <= 0.008f) {
            snprintf(db_buf, sizeof(db_buf), "-INF DB");
        } else {
            snprintf(db_buf, sizeof(db_buf), "%+.1f DB", -48.0f + pk_max * 51.0f);
        }
        ui_label_set_text_if_changed(s_ui.vu_db_lbl, db_buf);
        ui_set_text_color_if_changed(s_ui.vu_db_lbl, (pk_max >= 0.78f) ? accent : UI_COLOR_SILVER);
    }

    // 3. 状态提示
    if (audio->live) {
        ui_label_set_text_if_changed(s_ui.hdr_right, audio->playing ? "LIVE 60HZ" : "SIGNAL");
        ui_set_text_color_if_changed(s_ui.hdr_right, audio->playing ? accent : UI_COLOR_SILVER);
    } else if (tel->mode == TELEMETRY_MODE_DEMO) {
        ui_label_set_text_if_changed(s_ui.hdr_right, "DEMO");
        ui_set_text_color_if_changed(s_ui.hdr_right, UI_COLOR_MUTED);
    } else {
        ui_label_set_text_if_changed(s_ui.hdr_right, "STANDBY");
        ui_set_text_color_if_changed(s_ui.hdr_right, UI_COLOR_DIM);
    }

    // 4. 正在播放元数据
    if (audio->media_version != s_ui.last_media_ver || cfg_changed) {
        s_ui.last_media_ver = audio->media_version;
        char src_buf[48];
        snprintf(src_buf, sizeof(src_buf), "NOW PLAYING // %s", audio->source[0] ? audio->source : "WASAPI");
        ui_label_set_text_if_changed(s_ui.np_source_lbl, src_buf);

        ui_label_set_text_if_changed(s_ui.np_title_lbl, audio->title);
        ui_label_set_text_if_changed(s_ui.np_artist_lbl, audio->artist);

        char t_pos[16], t_dur[16], t_buf[40];
        int32_t pw = 0;
        if (audio->dur_sec > 0) {
            format_mmss(audio->pos_sec, t_pos, sizeof(t_pos));
            format_mmss(audio->dur_sec, t_dur, sizeof(t_dur));
            snprintf(t_buf, sizeof(t_buf), "%s / %s", t_pos, t_dur);
            uint32_t clamped = audio->pos_sec > audio->dur_sec ? audio->dur_sec : audio->pos_sec;
            pw = (int32_t)((uint64_t)clamped * (uint64_t)AUD_INNER_W / (uint64_t)audio->dur_sec);
        } else {
            snprintf(t_buf, sizeof(t_buf), audio->playing ? "LIVE STREAM" : "--:-- / --:--");
            pw = audio->playing ? AUD_INNER_W : 0;
        }
        ui_set_bar_if_changed(s_ui.np_prog_fill, pw, accent);
        lv_obj_set_pos(s_ui.np_prog_dot, AUD_MX + pw - 4, 431);
        ui_label_set_text_if_changed(s_ui.np_time_lbl, t_buf);
        ui_label_set_text_if_changed(s_ui.btn_play_lbl, audio->playing ? LV_SYMBOL_PAUSE : LV_SYMBOL_PLAY);
        s_ui.last_playing = audio->playing;
    }

    // 4b. SMTC 专辑封面硬件 JPEG 解码
    if (audio->art_version != s_ui.last_art_ver || cfg_changed) {
        s_ui.last_art_ver = audio->art_version;
        if (audio->has_art) {
            if (s_art_rgb565 == NULL) {
                s_art_rgb565 = gallery_hw_jpeg_alloc_output(144U * 144U * 2U + 4096U, &s_art_rgb565_cap);
            }
            if (s_art_jpg_tmp == NULL) {
                s_art_jpg_tmp = (uint8_t *)heap_caps_malloc(AUDIO_ART_MAX_BYTES, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
            }
            size_t jpg_len = 0;
            if (s_art_rgb565 != NULL && s_art_jpg_tmp != NULL &&
                audio_store_copy_art_jpeg(s_art_jpg_tmp, AUDIO_ART_MAX_BYTES, &jpg_len, NULL) &&
                gallery_hw_jpeg_decode_mem(s_art_jpg_tmp, jpg_len, s_art_rgb565, s_art_rgb565_cap,
                                           144, 144, &s_art_dsc)) {
                lv_image_set_src(s_ui.np_art_img, &s_art_dsc);
                lv_obj_clear_flag(s_ui.np_art_img, LV_OBJ_FLAG_HIDDEN);
                lv_obj_invalidate(s_ui.np_art_img);
            }
        } else {
            lv_obj_add_flag(s_ui.np_art_img, LV_OBJ_FLAG_HIDDEN);
        }
    }

    // 4c. DirectWrite/GDI 中日韩歌名位图刷新
    if (audio->np_bmp_version != s_ui.last_np_bmp_ver || cfg_changed) {
        s_ui.last_np_bmp_ver = audio->np_bmp_version;
        if (audio->has_np_bmp) {
            if (s_np_a8_buf == NULL) {
                s_np_a8_buf = (uint8_t *)heap_caps_malloc(AUDIO_NP_BMP_W * AUDIO_NP_BMP_H, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
            }
            if (s_np_a8_buf != NULL &&
                audio_store_build_np_bmp_a8(s_np_a8_buf, AUDIO_NP_BMP_W * AUDIO_NP_BMP_H, &s_np_dsc, NULL)) {
                lv_image_set_src(s_ui.np_bmp_img, &s_np_dsc);
                lv_obj_clear_flag(s_ui.np_bmp_img, LV_OBJ_FLAG_HIDDEN);
                lv_obj_add_flag(s_ui.np_title_lbl, LV_OBJ_FLAG_HIDDEN);
                lv_obj_add_flag(s_ui.np_artist_lbl, LV_OBJ_FLAG_HIDDEN);
                lv_obj_invalidate(s_ui.np_bmp_img);
            }
        } else {
            lv_obj_add_flag(s_ui.np_bmp_img, LV_OBJ_FLAG_HIDDEN);
            lv_obj_clear_flag(s_ui.np_title_lbl, LV_OBJ_FLAG_HIDDEN);
            lv_obj_clear_flag(s_ui.np_artist_lbl, LV_OBJ_FLAG_HIDDEN);
        }
    }

    // 5. 主音量与静音回显
    if (!s_ui.vol_dragging &&
        (audio->volume_pct != s_ui.last_vol_pct || audio->muted != s_ui.last_muted || cfg_changed)) {
        s_ui.last_vol_pct = audio->volume_pct;
        s_ui.last_muted = audio->muted;
        lv_slider_set_value(s_ui.vol_slider, (int32_t)audio->volume_pct, LV_ANIM_OFF);
        if (audio->muted) {
            ui_label_set_text_if_changed(s_ui.vol_val_lbl, "OFF");
            ui_label_set_text_if_changed(s_ui.vol_unit_lbl, "");
            ui_set_text_color_if_changed(s_ui.vol_val_lbl, accent);
            lv_obj_set_style_bg_color(s_ui.vol_btn_mute, accent, 0);
            lv_obj_set_style_border_color(s_ui.vol_btn_mute, accent, 0);
            ui_set_text_color_if_changed(s_ui.vol_mute_lbl, lv_color_hex(0xFFFFFF));
        } else {
            char vbuf[12];
            snprintf(vbuf, sizeof(vbuf), "%u", (unsigned)audio->volume_pct);
            ui_label_set_text_if_changed(s_ui.vol_val_lbl, vbuf);
            ui_label_set_text_if_changed(s_ui.vol_unit_lbl, "%");
            ui_set_text_color_if_changed(s_ui.vol_val_lbl, UI_COLOR_WHITE);
            lv_obj_set_style_bg_color(s_ui.vol_btn_mute, UI_COLOR_BG, 0);
            lv_obj_set_style_border_color(s_ui.vol_btn_mute, UI_COLOR_RULE, 0);
            ui_set_text_color_if_changed(s_ui.vol_mute_lbl, UI_COLOR_SILVER);
        }
    }
}
