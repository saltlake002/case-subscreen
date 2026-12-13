#pragma once
#include "lvgl.h"

typedef struct {
    lv_obj_t *idx_lbl;
    lv_obj_t *total_val;
    lv_obj_t *total_unit;
    lv_obj_t *split_lbl;
    lv_obj_t *cpu_seg;
    lv_obj_t *gpu_seg;
    lv_obj_t *cpu_lbl;
    lv_obj_t *gpu_dot;
    lv_obj_t *gpu_lbl;
    int32_t bar_w;
    int32_t bar_x;
    int32_t bar_y;
    int32_t last_cw;
} ui_power_block_t;

void ui_power_block_create(lv_obj_t *parent, ui_power_block_t *pb,
                           int32_t x, int32_t y, int32_t w, const char *idx_txt);
void ui_power_block_update(ui_power_block_t *pb, bool valid, float cpu_w, float gpu_w, lv_color_t accent);
