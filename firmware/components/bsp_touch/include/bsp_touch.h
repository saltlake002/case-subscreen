// -*- coding: utf-8 -*-
#pragma once

#include "driver/i2c_master.h"
#include "esp_err.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @brief 获取共享 I2C1 总线句柄（GPIO28/29：AXP2101 0x34 + FL51277 触摸 0x55）。
 */
esp_err_t bsp_touch_get_i2c_bus(i2c_master_bus_handle_t *out_bus);

/**
 * @brief 初始化 FL51277 Sitronix 0x55 触摸并绑定到 LVGL 显示对象。
 *        必须在 bsp_display_init() 完成屏幕复位之后调用；绝不再翻转共用复位脚 GPIO26。
 */
esp_err_t bsp_touch_init(lv_display_t *disp);

#ifdef __cplusplus
}
#endif
