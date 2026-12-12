// -*- coding: utf-8 -*-
#pragma once

#include <stdint.h>
#include "esp_err.h"

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @brief 从 NVS 读取上次保存的亮度百分比（默认 45%，范围 5..100）。
 */
uint8_t brightness_ctrl_load_initial(void);

/**
 * @brief 平滑调整屏幕背光并标记延迟写入 NVS（避免拖动滑块频繁擦写 Flash）。
 */
esp_err_t brightness_ctrl_set(uint8_t percent);

/**
 * @brief 零延迟立即调整背光（用于手指拖动滑块实时跟手）。
 */
esp_err_t brightness_ctrl_set_immediate(uint8_t percent);

/**
 * @brief 获取当前亮度百分比。
 */
uint8_t brightness_ctrl_get(void);

/**
 * @brief 周期性调用（如 1Hz），若亮度已变更且静默超过 1.5s 则落盘到 NVS。
 */
void brightness_ctrl_flush_if_dirty(void);

#ifdef __cplusplus
}
#endif
