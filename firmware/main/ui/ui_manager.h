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
 * @brief 开机早期读取 NVS 中保存的 180° 倒装状态，保证首帧即正确方向。
 */
bool ui_manager_load_saved_rot180(void);

/**
 * @brief 创建整个 440x1920 Monolith v3.0 无顶栏 5 页硬件监控 UI：
 *        0=SWISS, 1=BRAUN, 2=MATRIX, 3=AVIONICS, 4=CONTROL
 *        开机自动从 NVS 恢复表盘/主题/方向，并启动 60Hz VSync 对齐刷新定时器。
 */
esp_err_t ui_manager_init(lv_display_t *disp);

/**
 * @brief 外部线程安全请求切换页面（0..4）。
 */
void ui_manager_request_page(uint8_t page_idx);

/**
 * @brief 外部线程安全同步亮度变化（如电脑端通过 USB $B 指令调光）。
 */
void ui_manager_request_brightness(uint8_t percent);

/**
 * @brief 外部线程安全通知主题色/温控预警阈值已更新，安排防抖写入 NVS。
 */
void ui_manager_notify_theme_changed(void);

/**
 * @brief 外部线程安全请求进入/退出零漏光睡眠（如 PC 锁屏/休眠同步）。
 */
void ui_manager_request_sleep(bool sleep);

/**
 * @brief 外部线程安全请求切换 0°/180° 硬件倒装翻转并持久化到 NVS。
 */
void ui_manager_request_rot180(bool rot180);

/**
 * @brief 外部线程安全切换纯黑（false）/ 白色（true）主题并持久化到 NVS。
 */
void ui_manager_request_light_theme(bool light);

/**
 * @brief 外部线程安全更新全屏 USB OTA 升级进度浮层。
 */
void ui_manager_set_ota_progress(bool active, uint8_t pct, const char *status_text);

/**
 * @brief 收到电脑端实时遥测帧时通知 UI（用于电脑重新开机后从离线自动睡眠瞬间唤醒）。
 */
void ui_manager_notify_live_rx(void);

#ifdef __cplusplus
}
#endif
