// -*- coding: utf-8 -*-
// 表盘 04「AVIONICS / 航电纵贯光轴 HUD」
#pragma once

#include "lvgl.h"
#include "core/telemetry_model.h"

#ifdef __cplusplus
extern "C" {
#endif

void face_avionics_create(lv_obj_t *parent);
void face_avionics_update(const telemetry_snapshot_t *snap);

#ifdef __cplusplus
}
#endif
