// -*- coding: utf-8 -*-
#pragma once

#include <stdbool.h>
#include "core/pad_store.h"
#include "core/telemetry_model.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef struct {
    void (*on_action)(const char *action_cmd);
    void (*on_toggle_theme)(void);
    void (*on_sleep_now)(void);
} mode_pad_callbacks_t;

void mode_pad_create(lv_obj_t *parent, const mode_pad_callbacks_t *cbs);
void mode_pad_tick(float dt_sec);
void mode_pad_update(const pad_status_t *pad, const telemetry_snapshot_t *tel);
bool mode_pad_pomodoro_alarming(void);

#ifdef __cplusplus
}
#endif
