// -*- coding: utf-8 -*-
#pragma once

#include "core/telemetry_model.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

void mode_life_create(lv_obj_t *parent);
void mode_life_tick(float dt_sec, const telemetry_snapshot_t *tel);
void mode_life_update(const telemetry_snapshot_t *tel);

#ifdef __cplusplus
}
#endif
