// -*- coding: utf-8 -*-
// 页面 05「CONTROL / Monolith v3.0 无卡片控制台」
#pragma once

#include <stdbool.h>
#include <stdint.h>
#include "core/telemetry_model.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*page_control_select_face_cb_t)(uint8_t face_idx);
typedef void (*page_control_u8_cb_t)(uint8_t val);
typedef void (*page_control_bool_cb_t)(bool enabled);
typedef void (*page_control_void_cb_t)(void);

typedef struct {
    page_control_select_face_cb_t on_select_face;
    page_control_u8_cb_t on_brightness_local;
    page_control_bool_cb_t on_toggle_rot180;
    page_control_bool_cb_t on_toggle_light_theme;
    page_control_bool_cb_t on_toggle_touch_lock;
    page_control_void_cb_t on_sleep_now;
} page_control_callbacks_t;

void page_control_create(lv_obj_t *parent, const page_control_callbacks_t *cbs);
void page_control_update(const telemetry_snapshot_t *snap);
void page_control_sync_brightness(uint8_t percent);
void page_control_sync_active_face(uint8_t face_idx);
void page_control_sync_theme(uint32_t accent_rgb);
void page_control_sync_rot180(bool rot180);
void page_control_sync_light_theme(bool light);
void page_control_sync_touch_lock(bool locked);

#ifdef __cplusplus
}
#endif
