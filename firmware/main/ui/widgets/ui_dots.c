#include "ui_dots.h"
#include <math.h>
#include <string.h>

static const uint8_t *glyph_5x7(char ch, int *out_cols)
{
    static const uint8_t G_0[7] = {0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E};
    static const uint8_t G_1[7] = {0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E};
    static const uint8_t G_2[7] = {0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F};
    static const uint8_t G_3[7] = {0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E};
    static const uint8_t G_4[7] = {0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02};
    static const uint8_t G_5[7] = {0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E};
    static const uint8_t G_6[7] = {0x0E, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x0E};
    static const uint8_t G_7[7] = {0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08};
    static const uint8_t G_8[7] = {0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E};
    static const uint8_t G_9[7] = {0x0E, 0x11, 0x11, 0x0F, 0x01, 0x01, 0x0E};
    static const uint8_t G_D[7] = {0x0C, 0x12, 0x0C, 0x00, 0x00, 0x00, 0x00}; // °
    static const uint8_t G_C[7] = {0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E};
    static const uint8_t G_F[7] = {0x1F, 0x10, 0x1E, 0x10, 0x10, 0x10, 0x10};
    static const uint8_t G_P[7] = {0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10};
    static const uint8_t G_S[7] = {0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E};
    static const uint8_t G_W[7] = {0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11};
    static const uint8_t G_M[7] = {0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00}; // -
    static const uint8_t G_SP[7] = {0, 0, 0, 0, 0, 0, 0};

    *out_cols = 5;
    switch (ch) {
        case '0': return G_0;
        case '1': return G_1;
        case '2': return G_2;
        case '3': return G_3;
        case '4': return G_4;
        case '5': return G_5;
        case '6': return G_6;
        case '7': return G_7;
        case '8': return G_8;
        case '9': return G_9;
        case 'd': return G_D;
        case 'C': return G_C;
        case 'F': return G_F;
        case 'P': return G_P;
        case 'S': return G_S;
        case 'W': return G_W;
        case '-': return G_M;
        default:
            *out_cols = 2;
            return G_SP;
    }
}

static inline void draw_led_bloom_dot(lv_layer_t *layer, int32_t x, int32_t y, int32_t d,
                                      lv_color_t col, bool strong_bloom)
{
    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = LV_RADIUS_CIRCLE;
    rd.bg_color = col;

    const bool light = ui_theme_is_light();
    if (strong_bloom) {
        // 对齐桌面 Direct2D Soft LED bloom (rad + 2.2 @ 0.14)，双层同心光晕让 IPS 泛光更柔和自然
        if (d >= 5) {
            rd.bg_opa = light ? 10 : 20;
            lv_area_t outer = { x - 3, y - 3, x + d + 2, y + d + 2 };
            lv_draw_rect(layer, &rd, &outer);

            rd.bg_opa = light ? 20 : 42;
            lv_area_t inner = { x - 2, y - 2, x + d + 1, y + d + 1 };
            lv_draw_rect(layer, &rd, &inner);
        } else {
            rd.bg_opa = light ? 18 : 38;
            lv_area_t inner = { x - 2, y - 2, x + d + 1, y + d + 1 };
            lv_draw_rect(layer, &rd, &inner);
        }
    } else if (!light) {
        // 点阵条 / 功耗条的轻量荧光溢出，避免 10px 紧凑栅格互相糊连
        rd.bg_opa = 26;
        lv_area_t halo = { x - 2, y - 2, x + d + 1, y + d + 1 };
        lv_draw_rect(layer, &rd, &halo);
    }

    rd.bg_opa = LV_OPA_COVER;
    lv_area_t core = { x, y, x + d - 1, y + d - 1 };
    lv_draw_rect(layer, &rd, &core);
}

// 在 LVGL 创建绘图任务之前裁剪整列，保留左右光晕。这里是 DRAW_POST，非异步 draw unit。
static inline bool column_visible(const lv_layer_t *layer, int32_t x, int32_t diameter)
{
    return x - 3 <= layer->_clip_area.x2 && x + diameter + 2 >= layer->_clip_area.x1;
}

static void on_dot_text_draw(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    ui_dot_text_t *st = (ui_dot_text_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    // draw_box 已向外扩 4px 以防光晕裁剪，这里回正到与桌面端一致的 (+2, +4) 起笔坐标
    const int32_t x0 = coords.x1 + 6;
    const int32_t y0 = coords.y1 + 8;
    const int32_t pitch = st->size.pitch;
    const int32_t d = st->size.diameter;

    lv_draw_rect_dsc_t off_rd;
    lv_draw_rect_dsc_init(&off_rd);
    off_rd.radius = LV_RADIUS_CIRCLE;
    off_rd.bg_color = UI_COLOR_DOT_OFF;
    off_rd.bg_opa = LV_OPA_COVER;

    int32_t ox = x0;
    const size_t len = strlen(st->text);
    for (size_t idx = 0; idx < len; idx++) {
        int cols = 5;
        const uint8_t *g = glyph_5x7(st->text[idx], &cols);
        const bool is_red = (st->accent_from >= 0 && (int32_t)idx >= st->accent_from);

        const int32_t glyph_w = (cols - 1) * pitch + d;
        if (!column_visible(layer, ox, glyph_w)) {
            ox += (cols + 1) * pitch;
            continue;
        }
        for (int r = 0; r < 7; r++) {
            const uint8_t row = g[r];
            for (int c = 0; c < cols; c++) {
                const bool on = (cols == 5) && ((row & (1U << (4 - c))) != 0);
                const int32_t px = ox + c * pitch;
                const int32_t py = y0 + r * pitch;
                if (on) {
                    const lv_color_t col = is_red ? st->accent : UI_COLOR_WHITE;
                    draw_led_bloom_dot(layer, px, py, d, col, true);
                } else {
                    lv_area_t a = { px, py, px + d - 1, py + d - 1 };
                    lv_draw_rect(layer, &off_rd, &a);
                }
            }
        }
        ox += (cols + 1) * pitch;
    }
}

static void on_dot_bar_draw(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    ui_dot_bar_t *st = (ui_dot_bar_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    const int32_t x0 = coords.x1 + 4;
    const int32_t y0 = coords.y1 + 4;

    lv_draw_rect_dsc_t off_rd;
    lv_draw_rect_dsc_init(&off_rd);
    off_rd.radius = LV_RADIUS_CIRCLE;
    off_rd.bg_color = UI_COLOR_DOT_OFF;
    off_rd.bg_opa = LV_OPA_COVER;

    const int cols = st->cfg.columns, rows = st->cfg.rows;
    const int pitch = st->cfg.pitch, d = st->cfg.diameter;

    for (int x = 0; x < cols; x++) {
        if (!column_visible(layer, x0 + x * pitch, d)) continue;
        const bool on = st->cfg.split || x < st->lit_cols;
        const int accent_from = st->cfg.split ? st->lit_cols : st->cfg.accent_from;
        const lv_color_t col = x >= accent_from ? st->accent : UI_COLOR_WHITE;
        for (int y = 0; y < rows; y++) {
            const int32_t px = x0 + x * pitch;
            const int32_t py = y0 + y * pitch;
            if (on) {
                draw_led_bloom_dot(layer, px, py, d, col, false);
            } else {
                lv_area_t a = { px, py, px + d - 1, py + d - 1 };
                lv_draw_rect(layer, &off_rd, &a);
            }
        }
    }
}

static void on_dot_hist_draw(lv_event_t *e)
{
    lv_obj_t *obj = lv_event_get_target(e);
    ui_dot_hist_t *st = (ui_dot_hist_t *)lv_event_get_user_data(e);
    lv_layer_t *layer = lv_event_get_layer(e);

    lv_area_t coords;
    lv_obj_get_coords(obj, &coords);
    const int32_t x0 = coords.x1 + 6;
    const int32_t y0 = coords.y1 + 8;

    lv_draw_rect_dsc_t rd;
    lv_draw_rect_dsc_init(&rd);
    rd.radius = LV_RADIUS_CIRCLE;

    const bool light = ui_theme_is_light();
    const lv_color_t dim_col = light ? UI_COLOR_DOT_OFF : lv_color_hex(0x121318);

    const int cols = st->cfg.columns, rows = st->cfg.rows;
    const int xp = st->cfg.pitch_x, yp = st->cfg.pitch_y, d = st->cfg.diameter;

    for (int x = 0; x < cols; x++) {
        if (!column_visible(layer, x0 + x * xp, d)) continue;
        int v = st->cols[x];
        int h_rows = 0;
        if (v >= 0) {
            if (v > 100) v = 100;
            h_rows = (int)lroundf(((float)v / 100.0f) * (float)rows);
            if (h_rows < 1 && v > 0) h_rows = 1;
        }

        for (int y = 0; y < rows; y++) {
            const int from_bot = rows - 1 - y;
            const bool on = (v >= 0) && (from_bot < h_rows);
            const int32_t px = x0 + x * xp;
            const int32_t py = y0 + y * yp;

            if (!on) {
                rd.bg_color = dim_col;
                rd.bg_opa = LV_OPA_COVER;
                lv_area_t a = { px, py, px + d - 1, py + d - 1 };
                lv_draw_rect(layer, &rd, &a);
            } else if (from_bot == h_rows - 1) {
                const lv_color_t pk = (v >= st->cfg.accent_above) ? st->accent : UI_COLOR_WHITE;
                draw_led_bloom_dot(layer, px, py, d, pk, true);
            } else {
                // 对齐桌面端柱体纵深渐亮 (0.16 + 0.34 * from_bot / h_rows)
                const float ratio = (float)from_bot / (float)(h_rows > 1 ? h_rows : 1);
                const uint8_t opa = (uint8_t)lroundf((light ? 60.0f : 41.0f) + ratio * (light ? 108.0f : 87.0f));
                rd.bg_color = UI_COLOR_WHITE;
                rd.bg_opa = opa;
                lv_area_t a = { px, py, px + d - 1, py + d - 1 };
                lv_draw_rect(layer, &rd, &a);
            }
        }
    }
}

void ui_dot_text_create(lv_obj_t *parent, ui_dot_text_t *st, ui_box_t box, ui_dot_size_t size)
{
    *st = (ui_dot_text_t){.size = size, .accent_from = -1};
    st->obj = ui_canvas_create(parent, box, on_dot_text_draw, st);
}

void ui_dot_text_layout(ui_dot_text_t *st, int32_t x, int32_t y, ui_dot_size_t size)
{
    lv_obj_set_pos(st->obj, x, y);
    if (st->size.pitch == size.pitch && st->size.diameter == size.diameter) return;
    st->size = size;
    lv_obj_invalidate(st->obj);
}

void ui_dot_text_set(ui_dot_text_t *st, const char *txt, int32_t accent_from, lv_color_t accent)
{
    lv_obj_t *obj = st->obj;
    if (strncmp(st->text, txt, sizeof(st->text) - 1) != 0 ||
        st->accent_from != accent_from ||
        !lv_color_eq(st->accent, accent)) {
        size_t n = strlen(txt);
        if (n >= sizeof(st->text)) n = sizeof(st->text) - 1;
        // 数值等宽且没有变色时，仅重绘变化的字符跨度。进位、变色和单位切换全量刷新。
        const bool digits = n == strlen(st->text) && accent_from == st->accent_from &&
                            lv_color_eq(st->accent, accent) &&
                            strspn(txt, "0123456789") == n && strspn(st->text, "0123456789") == n;
        size_t first = 0, end = n;
        if (digits) {
            while (first < n && st->text[first] == txt[first]) first++;
            while (end > first && st->text[end - 1] == txt[end - 1]) end--;
        }
        memcpy(st->text, txt, n);
        st->text[n] = '\0';
        st->accent_from = accent_from;
        st->accent = accent;
        if (digits && first < end) {
            ui_invalidate_columns(obj, 3 + (int32_t)first * 6 * st->size.pitch,
                               8 + ((int32_t)end * 6 - 2) * st->size.pitch + st->size.diameter);
        } else {
            lv_obj_invalidate(obj);
        }
    }
}


void ui_dot_bar_create(lv_obj_t *parent, ui_dot_bar_t *st, ui_box_t box, ui_dot_bar_cfg_t cfg)
{
    *st = (ui_dot_bar_t){.cfg = cfg, .lit_cols = -1};
    st->obj = ui_canvas_create(parent, box, on_dot_bar_draw, st);
}

void ui_dot_bar_set(ui_dot_bar_t *st, float fraction, lv_color_t accent)
{
    const int lit = (int)lroundf(LV_CLAMP(0.0f, fraction, 1.0f) * st->cfg.columns);
    const int old = st->lit_cols;
    st->lit_cols = lit;
    if (old < 0 || !lv_color_eq(st->accent, accent)) {
        st->accent = accent;
        lv_obj_invalidate(st->obj);
    } else if (old != lit) {
        const int pitch = st->cfg.pitch;
        ui_invalidate_columns(st->obj, 4 + LV_MIN(old, lit) * pitch - 2,
                              4 + (LV_MAX(old, lit) - 1) * pitch + st->cfg.diameter + 1);
    }
}

void ui_dot_hist_create(lv_obj_t *parent, ui_dot_hist_t *st, ui_box_t box, ui_dot_hist_cfg_t cfg)
{
    cfg.columns = LV_MIN(cfg.columns, UI_DOT_HIST_MAX);
    *st = (ui_dot_hist_t){.cfg = cfg, .accent = UI_COLOR_RED};
    for (unsigned i = 0; i < cfg.columns; ++i) st->cols[i] = -1;
    st->obj = ui_canvas_create(parent, box, on_dot_hist_draw, st);
}

void ui_dot_hist_color(ui_dot_hist_t *st, lv_color_t accent)
{
    if (lv_color_eq(st->accent, accent)) return;
    st->accent = accent;
    lv_obj_invalidate(st->obj);
}

void ui_dot_hist_set(ui_dot_hist_t *st, const int16_t *samples, int count)
{
    int first = st->cfg.columns, last = -1;
    for (int i = 0; i < st->cfg.columns; i++) {
        const int index = count - st->cfg.columns + i;
        const int16_t v = index < 0 ? -1 : samples[index];
        if (st->cols[i] == v) continue;
        st->cols[i] = v;
        if (i < first) first = i;
        last = i;
    }
    if (last >= 0) {
        ui_invalidate_columns(st->obj, 3 + first * st->cfg.pitch_x,
                              8 + last * st->cfg.pitch_x + st->cfg.diameter);
    }
}
