// -*- coding: utf-8 -*-
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include "esp_err.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

// 自研 LVGL 9 调度器事件位（零 esp_lvgl_port 依赖）
#define BSP_LVGL_EVT_DISPLAY  (1U << 0)
#define BSP_LVGL_EVT_TOUCH    (1U << 1)
#define BSP_LVGL_EVT_USER     (1U << 2)
#define BSP_LVGL_EVT_VSYNC    (1U << 3)

/**
 * @brief 初始化原生 FL51277 440x1920 60Hz MIPI-DSI 驱动、自研零空转 LVGL 9 调度器、
 *        CIE 感知 25kHz 硬件渐变背光及 PPA 防撕裂三缓冲引擎。
 */
bool bsp_display_frame_submitted(void);
esp_err_t bsp_display_init(uint8_t initial_brightness_pct, bool initial_rot180, lv_display_t **out_disp);

/**
 * @brief 自研 LVGL 递归互斥锁与无锁事件唤醒（timeout_ms=0 表示永久等待）。
 */
bool bsp_lvgl_lock(uint32_t timeout_ms);
void bsp_lvgl_unlock(void);
void bsp_lvgl_wake(uint32_t event_bits);
// 在 LVGL 锁内绑定常驻 UI 定时器，跨任务请求由调度线程合并处理。
void bsp_lvgl_bind_ui_timer(lv_timer_t *timer);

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
 * @brief 控制面板深度睡眠/唤醒（DISPOFF + SLPIN 真深度低功耗休眠；唤醒自动恢复 2-Lane + 淡入背光）。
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

/**
 * @brief 从 LVGL 当前已渲染的整屏 RGB888 缓冲快速拷贝指定行带（必须在 LVGL 锁内调用）。
 */
esp_err_t bsp_display_capture_lv_region(uint8_t *dst_rgb888, size_t dst_bytes,
                                        int32_t y_offset, int32_t height);

/**
 * @brief 配置滑动期 PPA 硬件直出合成帧（必须在 LVGL 锁内调用）。
 *        开启后，lv_flush_cb 绕过 CPU 像素拷贝，直接由 PPA SRM 将左右两页 440xcontent_h
 *        RGB888 快照拼入背板。overlay_rows 为内容区顶部由实时画布覆盖的行数。
 */
void bsp_display_set_swipe_frame(const uint8_t *left_rgb888,
                                 const uint8_t *right_rgb888,
                                 int32_t split_x,
                                 int32_t content_y,
                                 int32_t content_h,
                                 int32_t overlay_rows);

/**
 * @brief 退出滑动期 PPA 硬件直出模式，自动将三缓冲全部无缝重同步回 LVGL 实时画布。
 */
void bsp_display_clear_swipe_frame(void);

/**
 * @brief 零重绘滑动落地：用 PPA 将落位页快照直接回填至 s_lv_buf（保留顶部叠加行与底栏），
 *        随后关闭滑动合成态并将三缓冲全部标记为需 PPA 整帧同步，彻底杜绝残留偏移帧抽搐。
 */
esp_err_t bsp_display_finish_swipe_seamless(const uint8_t *landed_rgb888,
                                            size_t src_bytes,
                                            int32_t content_y,
                                            int32_t content_h,
                                            int32_t overlay_rows);

typedef struct {
    uint32_t swipe_first_us;
    uint32_t landing_frame_us;
    uint32_t landing_pixels;
    uint32_t swipe_frames;
    uint32_t swipe_dur_ms;
    uint32_t swipe_avg_wait_us;
    uint32_t swipe_avg_ppa_us;
    uint32_t swipe_max_frame_us;
    uint32_t swipe_fail_cnt;
    uint32_t capture_last_us;
    uint32_t restore_last_us;
    uint32_t swipe_max_inv_px;
} bsp_display_perf_t;

void bsp_display_mark_swipe_start(int64_t start_us);
void bsp_display_get_perf(bsp_display_perf_t *out);

#ifdef __cplusplus
}
#endif
