#pragma once
#include "lvgl.h"

#define UI_DOCK_COUNT 5
#define UI_DOCK_LABELS { "MON", "AUD", "GAL", "AI", "TKN" }

typedef struct {
    lv_obj_t *root;
    lv_obj_t *hits[UI_DOCK_COUNT], *bars[UI_DOCK_COUNT];
    lv_obj_t *nums[UI_DOCK_COUNT], *labels[UI_DOCK_COUNT];
} ui_dock_t;

void ui_dock_create(ui_dock_t *dock, lv_obj_t *parent, const char *const labels[], lv_event_cb_t click);
void ui_dock_restyle(ui_dock_t *dock);
void ui_dock_select(ui_dock_t *dock, uint8_t mode, lv_color_t accent);
