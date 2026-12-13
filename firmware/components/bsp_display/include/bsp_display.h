// -*- coding: utf-8 -*-
#pragma once

#include <stdbool.h>
#include <stdint.h>
#include "esp_err.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @brief 初始化 FL51277 440x1920 60Hz MIPI-DSI 显示、CIE 感知 25kHz 硬件渐变背光及防撕裂 LVGL 9。
 *
 * @param initial_brightness_pct 开机目标亮度（0~100，开机 550ms 优雅淡入）
 * @param initial_rot180         是否初始 180° 硬件倒装翻转（PPA 零开销）
 * @param out_disp               返回已注册的 LVGL 显示句柄
 */
bool bsp_display_frame_submitted(void);
esp_err_t bsp_display_init(uint8_t initial_brightness_pct, bool initial_rot180, lv_display_t **out_disp);

/**
 * @brief 平滑设置背光亮度百分比（0~100，CIE 1931 曲线 + 硬件无级淡入淡出）。
 */
esp_err_t bsp_display_set_brightness(uint8_t percent);

/**
 * @brief 按指定渐变时长设置背光亮度（fade_ms=0 表示立即生效，适合触控滑块实时跟手）。
 */
esp_err_t bsp_display_fade_brightness(uint8_t percent, uint32_t fade_ms);

/**
 * @brief 获取当前目标背光亮度百分比（睡眠时保留唤醒恢复目标值）。
 */
uint8_t bsp_display_get_brightness(void);

/**
 * @brief 控制面板睡眠/唤醒（睡眠时硬件平滑淡出至 0 并关闭显示输出，零漏光零功耗；唤醒 320ms 平滑淡入）。
 */
esp_err_t bsp_display_set_sleep(bool sleep);
bool bsp_display_is_sleeping(void);

/**
 * @brief 硬件级 0°/180° 翻转（ESP32-P4 PPA SRM 零 CPU 开销，方便机箱走线）。
 */
void bsp_display_set_rotation_180(bool rot180);
bool bsp_display_get_rotation_180(void);

/**
 * @brief 获取实测 DPI 刷新计数（可用于诊断 60Hz 刷新稳定性）。
 */
uint32_t bsp_display_get_vsync_count(void);

#ifdef __cplusplus
}
#endif
