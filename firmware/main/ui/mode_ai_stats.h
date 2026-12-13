// -*- coding: utf-8 -*-
#pragma once

#include "core/ai_store.h"
#include "core/telemetry_model.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

void mode_ai_stats_create(lv_obj_t *parent);
void mode_ai_stats_update(const ai_snapshot_t *ai, const telemetry_snapshot_t *tel);

#ifdef __cplusplus
}
#endif
