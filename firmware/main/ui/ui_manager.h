// -*- coding: utf-8 -*-
#pragma once

#include <stdint.h>
#include "esp_err.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @brief 创建整个 440x1920 Monolith 5 页硬件监控 UI：
 *        0=SWISS, 1=BRAUN, 2=MATRIX, 3=AVIONICS, 4=CONTROL
 *        开机自动从 NVS 恢复上次选中的表盘（0..3），并启动 30Hz 插值刷新定时器。
 */
esp_err_t ui_manager_init(lv_display_t *disp);

/**
 * @brief 外部线程安全请求切换页面（0=SWISS, 1=BRAUN, 2=MATRIX, 3=AVIONICS, 4=CONTROL）。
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

#ifdef __cplusplus
}
#endif
