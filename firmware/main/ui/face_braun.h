// -*- coding: utf-8 -*-
// 表盘 02「BRAUN / 博朗 · TE 游标仪器」
#pragma once

#include "lvgl.h"
#include "core/telemetry_model.h"

#ifdef __cplusplus
extern "C" {
#endif

void face_braun_create(lv_obj_t *parent);
void face_braun_update(const telemetry_snapshot_t *snap);

#ifdef __cplusplus
}
#endif
