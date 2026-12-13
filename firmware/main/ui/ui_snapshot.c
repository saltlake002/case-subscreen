#include "ui_snapshot.h"
// Keep LVGL 9's refresh context internals confined to this adapter.
#include "src/core/lv_refr_private.h"
#include "src/display/lv_display_private.h"

bool ui_snapshot_band(lv_obj_t *page, lv_draw_buf_t *dest, int32_t first, int32_t rows)
{
    lv_obj_update_layout(page);
    lv_display_t *disp = lv_obj_get_display(page);
    const int32_t height = lv_obj_get_height(page);
    if (!disp || first < 0 || rows <= 0 || first >= height ||
        lv_obj_get_width(page) != dest->header.w || height != dest->header.h ||
        lv_obj_has_flag(page, LV_OBJ_FLAG_HIDDEN)) return false;

    lv_layer_t layer;
    lv_layer_init(&layer);
    layer.draw_buf = dest;
    layer.color_format = LV_COLOR_FORMAT_RGB888;
    lv_obj_get_coords(page, &layer.buf_area);
    lv_area_t clip = layer.buf_area;
    clip.y1 += first;
    clip.y2 = LV_MIN(clip.y2, clip.y1 + rows - 1);
    layer._clip_area = layer.phy_clip_area = clip;
    lv_draw_unit_send_event(NULL, LV_EVENT_CHILD_CREATED, &layer);

    lv_display_t *previous = lv_refr_get_disp_refreshing();
    lv_layer_t *head = disp->layer_head;
    disp->layer_head = &layer;
    lv_refr_set_disp_refreshing(disp);
    lv_obj_redraw(&layer, page);
    layer.all_tasks_added = true;
    while (layer.draw_task_head) {
        lv_draw_dispatch_wait_for_request();
        lv_draw_dispatch();
    }
    disp->layer_head = head;
    lv_refr_set_disp_refreshing(previous);
    lv_draw_unit_send_event(NULL, LV_EVENT_SCREEN_LOAD_START, &layer);
    lv_draw_unit_send_event(NULL, LV_EVENT_CHILD_DELETED, &layer);
    return true;
}

void ui_snapshot_reveal(lv_obj_t *tiles, lv_obj_t **pages, unsigned count, int32_t x, int32_t y)
{
    lv_display_t *disp = lv_obj_get_display(tiles);
    lv_display_enable_invalidation(disp, false);
    lv_obj_set_pos(tiles, x, y);
    for (unsigned i = 0; i < count; ++i) {
        if (pages[i]) lv_obj_clear_flag(pages[i], LV_OBJ_FLAG_HIDDEN);
    }
    lv_obj_update_layout(tiles);
    lv_display_enable_invalidation(disp, true);
}

bool ui_snapshot_damage(lv_display_t *disp, int32_t top, int32_t bottom, lv_area_t *area)
{
    bool found = false;
    for (unsigned i = 0; i < disp->inv_p; ++i) {
        lv_area_t a = disp->inv_areas[i];
        if (a.y2 < top || a.y1 >= bottom) continue;
        a.y1 = LV_MAX(a.y1, top);
        a.y2 = LV_MIN(a.y2, bottom - 1);
        if (!found) *area = a;
        else {
            area->x1 = LV_MIN(area->x1, a.x1);
            area->y1 = LV_MIN(area->y1, a.y1);
            area->x2 = LV_MAX(area->x2, a.x2);
            area->y2 = LV_MAX(area->y2, a.y2);
        }
        found = true;
    }
    return found;
}
