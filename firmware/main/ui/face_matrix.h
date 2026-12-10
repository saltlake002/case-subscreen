// -*- coding: utf-8 -*-
// 表盘 03「MATRIX / Nothing 点阵先锋」
#pragma once

#include "lvgl.h"
#include "core/telemetry_model.h"

#ifdef __cplusplus
extern "C" {
#endif

void face_matrix_create(lv_obj_t *parent);
void face_matrix_update(const telemetry_snapshot_t *snap);

#ifdef __cplusplus
}
#endif
