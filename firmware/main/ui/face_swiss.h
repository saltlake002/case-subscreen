// -*- coding: utf-8 -*-
// 表盘 01「SWISS / 瑞士印刷 · 徕卡极简」
#pragma once

#include "lvgl.h"
#include "core/telemetry_model.h"

#ifdef __cplusplus
extern "C" {
#endif

void face_swiss_create(lv_obj_t *parent);
void face_swiss_update(const telemetry_snapshot_t *snap);

#ifdef __cplusplus
}
#endif
