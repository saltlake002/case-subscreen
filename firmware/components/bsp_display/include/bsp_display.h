// -*- coding: utf-8 -*-
#pragma once

#include <stdint.h>
#include "esp_err.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @brief 初始化 FL51277 440x1920 60Hz MIPI-DSI 显示、25kHz PWM 背光及防撕裂 LVGL 9 显示对象。
 *        调用成功后 esp_lvgl_port 任务已运行，后续操作 LVGL 对象需在 lvgl_port_lock() 内执行。
 *
 * @param initial_brightness_pct 开机初始亮度（0~100）
 * @param out_disp               返回已注册的 LVGL 显示句柄
 */
esp_err_t bsp_display_init(uint8_t initial_brightness_pct, lv_display_t **out_disp);

/**
 * @brief 设置背光亮度百分比（0~100，SY7200 25kHz LEDC PWM）。
 */
esp_err_t bsp_display_set_brightness(uint8_t percent);

/**
 * @brief 获取当前背光亮度百分比。
 */
uint8_t bsp_display_get_brightness(void);

/**
 * @brief 获取实测 DPI 刷新计数（可用于诊断 60Hz 刷新稳定性）。
 */
uint32_t bsp_display_get_vsync_count(void);

#ifdef __cplusplus
}
#endif
