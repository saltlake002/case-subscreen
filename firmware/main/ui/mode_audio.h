// -*- coding: utf-8 -*-
#pragma once

#include <stdint.h>
#include "core/audio_store.h"
#include "core/telemetry_model.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*mode_audio_action_fn_t)(const char *action_cmd);

void mode_audio_create(lv_obj_t *parent, mode_audio_action_fn_t on_action);
void mode_audio_update(const audio_snapshot_t *audio, const telemetry_snapshot_t *tel);

#ifdef __cplusplus
}
#endif
