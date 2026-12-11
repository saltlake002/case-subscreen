// -*- coding: utf-8 -*-
// 页面 05「CONTROL / Monolith 无卡片控制台」
#pragma once

#include <stdint.h>
#include "core/telemetry_model.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*page_control_select_face_cb_t)(uint8_t face_idx);

void page_control_create(lv_obj_t *parent, page_control_select_face_cb_t on_select_face);
void page_control_update(const telemetry_snapshot_t *snap);
void page_control_sync_brightness(uint8_t percent);
void page_control_sync_active_face(uint8_t face_idx);
void page_control_sync_theme(uint32_t accent_rgb);

#ifdef __cplusplus
}
#endif
