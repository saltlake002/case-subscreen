// -*- coding: utf-8 -*-
#pragma once

#include <stdbool.h>
#include "driver/i2c_master.h"
#include "esp_err.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*bsp_touch_wake_cb_t)(void);

/**
 * @brief 获取共享 I2C1 总线句柄（GPIO28/29：AXP2101 0x34 + FL51277 触摸 0x55）。
 */
esp_err_t bsp_touch_get_i2c_bus(i2c_master_bus_handle_t *out_bus);

/**
 * @brief 初始化 FL51277 Sitronix 0x55 触摸并绑定到 LVGL 显示对象。
 *        必须在 bsp_display_init() 完成屏幕复位之后调用；绝不再翻转共用复位脚 GPIO26。
 */
esp_err_t bsp_touch_init(lv_display_t *disp);

/**
 * @brief 与屏幕 180° 倒装同步镜像触摸坐标。
 */
void bsp_touch_set_rotation_180(bool rot180);

/**
 * @brief 触控防误触锁 / 睡眠拦截唤醒回调（睡眠时首次轻点仅触发唤醒回调，不误触底层控件）。
 */
void bsp_touch_set_locked(bool locked);
bool bsp_touch_is_locked(void);
void bsp_touch_set_sleep_intercept(bool sleeping, bsp_touch_wake_cb_t on_wake);
void bsp_touch_set_unlock_cb(bsp_touch_wake_cb_t on_unlock);

typedef struct {
    uint32_t i2c_khz;
    uint32_t int_reads;
    uint32_t poll_reads;
    uint32_t avg_read_us;
    uint32_t max_read_us;
    uint32_t err_reads;
    bool     has_chksum;
} bsp_touch_perf_t;

void bsp_touch_get_perf(bsp_touch_perf_t *out);

#ifdef __cplusplus
}
#endif
