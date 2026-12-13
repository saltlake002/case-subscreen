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
 * @brief 创建整个 440x1920 Monolith OS v4.0 无顶栏 5 模态 UI：
 *        底部 Dock = 0:MON (含 4 套监控表盘) | 1:AUD | 2:GAL | 3:PAD | 4:LIF
 *        配置全归电脑端 Monolith Studio，副屏零设置页。
 */
bool ui_manager_tick_seen(void);
esp_err_t ui_manager_init(lv_display_t *disp);

/**
 * @brief 外部线程安全请求切换 MON 内部表盘（0=SWISS, 1=BRAUN, 2=MATRIX, 3=AVIONICS），并切回 MON 模态。
 */
void ui_manager_request_face(uint8_t face_idx);

/**
 * @brief 外部线程安全请求切换底部功能模态（0=MON, 1=AUD, 2=GAL, 3=PAD, 4=LIF）。
 */
void ui_manager_request_mode(uint8_t mode_idx);

/**
 * @brief 外部线程安全同步亮度变化（PC 通过 USB $B 指令调光）。
 */
void ui_manager_request_dim(bool dim);
void ui_manager_request_brightness(uint8_t percent);

/**
 * @brief 外部线程安全通知主题色/温控预警阈值已更新，安排防抖写入 NVS。
 */
void ui_manager_notify_theme_changed(void);

/**
 * @brief 外部线程安全请求进入/退出零漏光睡眠（PC 锁屏/休眠同步）。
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
 * @brief 外部线程安全设置触控防误触锁（PC 控制）。
 */
void ui_manager_request_touch_lock(bool locked);

/**
 * @brief 外部线程安全更新全屏 USB OTA 升级进度浮层。
 */
void ui_manager_set_ota_progress(bool active, uint8_t pct, const char *status_text);

/**
 * @brief 海报上传完成后跨线程请求解码并切至 GAL 海报视图。
 */
void ui_manager_notify_poster_uploaded(uint8_t slot);

/**
 * @brief 收到电脑端实时遥测帧时通知 UI（用于从离线自动睡眠瞬间唤醒）。
 */
void ui_manager_notify_live_rx(void);

typedef struct {
    uint32_t last_enter_us;
    uint32_t last_snap_us;
    uint32_t last_land_us;
    uint32_t prewarm_hits;
    uint32_t sync_misses;
    uint8_t  shift_step;
    uint8_t  slots_ready;
} ui_manager_perf_t;

void ui_manager_get_perf(ui_manager_perf_t *out);

#ifdef __cplusplus
}
#endif
