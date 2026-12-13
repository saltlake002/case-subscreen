#include "ui_power.h"
#include "ui_base.h"

void ui_power_block_create(lv_obj_t *parent, ui_power_block_t *pb,
                                         int32_t x, int32_t y, int32_t w, const char *idx_txt)
{
    pb->bar_x = x;
    pb->bar_y = y + 104;
    pb->bar_w = w;
    pb->last_cw = -1;

    pb->idx_lbl = ui_create_label(parent, idx_txt, &font_monolith_14, UI_COLOR_RED, 2);
    lv_obj_set_pos(pb->idx_lbl, x, y + 2);
    lv_obj_t *tit = ui_create_label(parent, "POWER", &font_monolith_16, UI_COLOR_WHITE, 3);
    lv_obj_set_pos(tit, x + 32, y);
    lv_obj_t *sub = ui_create_label(parent, "PACKAGE", &font_monolith_14, UI_COLOR_DIM, 2);
    lv_obj_set_pos(sub, x + w - 88, y + 2);
    lv_obj_set_width(sub, 88);
    lv_obj_set_style_text_align(sub, LV_TEXT_ALIGN_RIGHT, 0);

    pb->total_val = ui_create_label(parent, "279", &font_monolith_44, UI_COLOR_WHITE, 0);
    lv_obj_set_pos(pb->total_val, x - 2, y + 38);
    pb->total_unit = ui_create_label(parent, "W", &font_monolith_20, UI_COLOR_MUTED, 0);
    lv_obj_align_to(pb->total_unit, pb->total_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 6, -4);

    pb->split_lbl = ui_create_label(parent, "23%  /  77%", &font_monolith_16, UI_COLOR_SILVER, 0);
    lv_obj_set_pos(pb->split_lbl, x + w - 150, y + 58);
    lv_obj_set_width(pb->split_lbl, 150);
    lv_obj_set_style_text_align(pb->split_lbl, LV_TEXT_ALIGN_RIGHT, 0);

    pb->cpu_seg = lv_obj_create(parent);
    lv_obj_set_pos(pb->cpu_seg, x, y + 104);
    lv_obj_set_size(pb->cpu_seg, w / 2 - 2, 8);
    lv_obj_set_style_bg_color(pb->cpu_seg, UI_COLOR_WHITE, 0);
    lv_obj_set_style_bg_opa(pb->cpu_seg, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(pb->cpu_seg, 0, 0);
    lv_obj_set_style_radius(pb->cpu_seg, 4, 0);
    lv_obj_clear_flag(pb->cpu_seg, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    pb->gpu_seg = lv_obj_create(parent);
    lv_obj_set_pos(pb->gpu_seg, x + w / 2 + 2, y + 104);
    lv_obj_set_size(pb->gpu_seg, w - w / 2 - 2, 8);
    lv_obj_set_style_bg_color(pb->gpu_seg, UI_COLOR_RED, 0);
    lv_obj_set_style_bg_opa(pb->gpu_seg, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(pb->gpu_seg, 0, 0);
    lv_obj_set_style_radius(pb->gpu_seg, 4, 0);
    lv_obj_clear_flag(pb->gpu_seg, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    const int32_t ly = y + 126;
    lv_obj_t *cdot = lv_obj_create(parent);
    lv_obj_set_pos(cdot, x, ly + 6);
    lv_obj_set_size(cdot, 7, 7);
    lv_obj_set_style_bg_color(cdot, UI_COLOR_WHITE, 0);
    lv_obj_set_style_bg_opa(cdot, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(cdot, 0, 0);
    lv_obj_set_style_radius(cdot, LV_RADIUS_CIRCLE, 0);
    lv_obj_clear_flag(cdot, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    pb->cpu_lbl = ui_create_label(parent, "CPU  64 W", &font_monolith_16, UI_COLOR_SILVER, 0);
    lv_obj_set_pos(pb->cpu_lbl, x + 14, ly);

    pb->gpu_lbl = ui_create_label(parent, "GPU  215 W", &font_monolith_16, UI_COLOR_SILVER, 0);
    lv_obj_set_pos(pb->gpu_lbl, x + w - 140, ly);
    lv_obj_set_width(pb->gpu_lbl, 140);
    lv_obj_set_style_text_align(pb->gpu_lbl, LV_TEXT_ALIGN_RIGHT, 0);

    pb->gpu_dot = lv_obj_create(parent);
    lv_obj_set_pos(pb->gpu_dot, x + w - 120, ly + 6);
    lv_obj_set_size(pb->gpu_dot, 7, 7);
    lv_obj_set_style_bg_color(pb->gpu_dot, UI_COLOR_RED, 0);
    lv_obj_set_style_bg_opa(pb->gpu_dot, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(pb->gpu_dot, 0, 0);
    lv_obj_set_style_radius(pb->gpu_dot, LV_RADIUS_CIRCLE, 0);
    lv_obj_clear_flag(pb->gpu_dot, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
}

void ui_power_block_update(ui_power_block_t *pb, bool valid,
                                         float cpu_w, float gpu_w, lv_color_t accent)
{
    char buf[32];
    const float total = valid ? ((cpu_w + gpu_w) > 0.0f ? (cpu_w + gpu_w) : 0.0f) : 0.0f;
    const float cf = (valid && total > 0.5f)
                         ? ((cpu_w / total) < 0.0f ? 0.0f : ((cpu_w / total) > 1.0f ? 1.0f : (cpu_w / total)))
                         : 0.5f;

    ui_set_text_color_if_changed(pb->idx_lbl, accent);
    ui_set_bg_color_if_changed(pb->gpu_seg, accent);
    ui_set_bg_color_if_changed(pb->gpu_dot, accent);

    if (valid) snprintf(buf, sizeof(buf), "%d", (int)(total + 0.5f));
    else snprintf(buf, sizeof(buf), "--");
    if (ui_label_set_text_if_changed(pb->total_val, buf)) {
        lv_obj_update_layout(pb->total_val);
        lv_obj_align_to(pb->total_unit, pb->total_val, LV_ALIGN_OUT_RIGHT_BOTTOM, 6, -4);
    }

    if (valid) {
        const int cp = (int)(cf * 100.0f + 0.5f);
        snprintf(buf, sizeof(buf), "%d%%  /  %d%%", cp, 100 - cp);
    } else {
        snprintf(buf, sizeof(buf), "--%%  /  --%%");
    }
    ui_label_set_text_if_changed(pb->split_lbl, buf);

    int32_t cw = (int32_t)((float)pb->bar_w * cf + 0.5f);
    if (cw < 8) cw = 8;
    if (cw > pb->bar_w - 8) cw = pb->bar_w - 8;
    if (cw != pb->last_cw) {
        pb->last_cw = cw;
        lv_obj_set_width(pb->cpu_seg, cw - 2);
        lv_obj_set_x(pb->gpu_seg, pb->bar_x + cw + 2);
        lv_obj_set_width(pb->gpu_seg, pb->bar_w - cw - 2);
    }

    if (valid) snprintf(buf, sizeof(buf), "CPU  %d W", (int)(cpu_w + 0.5f));
    else snprintf(buf, sizeof(buf), "CPU  -- W");
    ui_label_set_text_if_changed(pb->cpu_lbl, buf);

    if (valid) snprintf(buf, sizeof(buf), "GPU  %d W", (int)(gpu_w + 0.5f));
    else snprintf(buf, sizeof(buf), "GPU  -- W");
    if (ui_label_set_text_if_changed(pb->gpu_lbl, buf)) {
        // Right-aligned text: approximate width to keep dot cleanly to its left
        const int32_t approx_w = (int32_t)strlen(buf) * 10;
        lv_obj_set_x(pb->gpu_dot, pb->bar_x + pb->bar_w - approx_w - 12);
    }
}
