#include "ui_dock.h"
#include "ui_base.h"

void ui_dock_create(ui_dock_t *dock, lv_obj_t *parent, const char *const labels[], lv_event_cb_t click)
{
    static const char *s_mode_nums[UI_DOCK_COUNT] = {"01", "02", "03", "04", "05"};
    dock->root = lv_obj_create(parent);
    lv_obj_set_size(dock->root, UI_SCREEN_W, UI_FOOTER_H);
    lv_obj_set_pos(dock->root, 0, UI_SCREEN_H - UI_FOOTER_H);
    lv_obj_set_style_bg_color(dock->root, UI_COLOR_BG, 0);
    lv_obj_set_style_bg_opa(dock->root, LV_OPA_COVER, 0);
    lv_obj_set_style_border_color(dock->root, UI_COLOR_RULE, 0);
    lv_obj_set_style_border_width(dock->root, 1, 0);
    lv_obj_set_style_border_side(dock->root, LV_BORDER_SIDE_TOP, 0);
    lv_obj_set_style_radius(dock->root, 0, 0);
    lv_obj_set_style_pad_all(dock->root, 0, 0);
    lv_obj_clear_flag(dock->root, LV_OBJ_FLAG_SCROLLABLE);

    const int32_t tab_w = UI_SCREEN_W / UI_DOCK_COUNT; // 88px
    for (uint8_t i = 0; i < UI_DOCK_COUNT; i++) {
        lv_obj_t *hit = lv_button_create(dock->root);
        lv_obj_set_size(hit, tab_w, UI_FOOTER_H);
        lv_obj_set_pos(hit, i * tab_w, 0);
        lv_obj_set_style_bg_color(hit, UI_COLOR_BG, 0);
        lv_obj_set_style_bg_opa(hit, LV_OPA_TRANSP, 0);
        lv_obj_set_style_border_width(hit, i > 0 ? 1 : 0, 0);
        lv_obj_set_style_border_side(hit, LV_BORDER_SIDE_LEFT, 0);
        lv_obj_set_style_border_color(hit, UI_COLOR_RULE_DIM, 0);
        lv_obj_set_style_radius(hit, 0, 0);
        lv_obj_set_style_shadow_width(hit, 0, 0);
        lv_obj_set_style_pad_all(hit, 0, 0);
        lv_obj_add_event_cb(hit, click, LV_EVENT_CLICKED, (void *)(uintptr_t)i);
        dock->hits[i] = hit;

        dock->bars[i] = lv_obj_create(hit);
        lv_obj_set_size(dock->bars[i], tab_w - 16, 3);
        lv_obj_set_style_radius(dock->bars[i], 0, 0);
        lv_obj_set_style_border_width(dock->bars[i], 0, 0);
        lv_obj_set_style_bg_color(dock->bars[i], UI_COLOR_BG, 0);
        lv_obj_set_style_bg_opa(dock->bars[i], LV_OPA_TRANSP, 0);
        lv_obj_clear_flag(dock->bars[i], LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
        lv_obj_align(dock->bars[i], LV_ALIGN_TOP_MID, 0, 0);

        dock->nums[i] = ui_create_label(hit, s_mode_nums[i], &font_monolith_14, UI_COLOR_DIM, 1);
        lv_obj_align(dock->nums[i], LV_ALIGN_TOP_MID, 0, 14);

        dock->labels[i] = ui_create_label(hit, labels[i], &font_monolith_16, UI_COLOR_MUTED, 2);
        lv_obj_align(dock->labels[i], LV_ALIGN_BOTTOM_MID, 0, -14);
    }
}

void ui_dock_restyle(ui_dock_t *dock)
{
    if (dock->root != NULL) {
        lv_obj_set_style_bg_color(dock->root, UI_COLOR_BG, 0);
        lv_obj_set_style_border_color(dock->root, UI_COLOR_RULE, 0);
        for (uint8_t i = 0; i < UI_DOCK_COUNT; i++) {
            if (dock->hits[i] != NULL) {
                lv_obj_set_style_border_color(dock->hits[i], UI_COLOR_RULE_DIM, 0);
            }
        }
    }
}

void ui_dock_select(ui_dock_t *dock, uint8_t mode, lv_color_t accent)
{
    for (uint8_t i = 0; i < UI_DOCK_COUNT; i++) {
        const bool active = (i == mode);
        ui_set_text_color_if_changed(dock->nums[i], active ? accent : UI_COLOR_DIM);
        ui_set_text_color_if_changed(dock->labels[i], active ? UI_COLOR_WHITE : UI_COLOR_MUTED);
        ui_set_bg_color_if_changed(dock->bars[i], active ? accent : UI_COLOR_BG);
        const lv_opa_t opa = active ? LV_OPA_COVER : LV_OPA_TRANSP;
        if (lv_obj_get_style_bg_opa(dock->bars[i], 0) != opa) {
            lv_obj_set_style_bg_opa(dock->bars[i], opa, 0);
        }
    }
}
