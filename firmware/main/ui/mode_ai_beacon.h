// -*- coding: utf-8 -*-
#pragma once

#include <stdbool.h>
#include "core/ai_store.h"
#include "core/telemetry_model.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef struct {
    void (*on_action)(const char *action_cmd);
} mode_ai_beacon_callbacks_t;

void mode_ai_beacon_create(lv_obj_t *parent, const mode_ai_beacon_callbacks_t *cbs);
void mode_ai_beacon_tick(float dt_sec, const ai_snapshot_t *ai);
void mode_ai_beacon_update(const ai_snapshot_t *ai, const telemetry_snapshot_t *tel);

#ifdef __cplusplus
}
#endif
