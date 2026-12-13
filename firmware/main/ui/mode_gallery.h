// -*- coding: utf-8 -*-
#pragma once

#include <stdint.h>
#include "core/gallery_store.h"
#include "core/telemetry_model.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

void mode_gallery_create(lv_obj_t *parent);
void mode_gallery_show_slot(uint8_t slot);
void mode_gallery_update(const telemetry_snapshot_t *tel);

#ifdef __cplusplus
}
#endif
