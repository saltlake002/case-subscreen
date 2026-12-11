// -*- coding: utf-8 -*-
#pragma once

#include <stdbool.h>
#include "telemetry_model.h"

#ifdef __cplusplus
extern "C" {
#endif

void telemetry_store_init(void);

/**
 * @brief 由通信层提交一帧最新采集的原始硬件监控数据（线程安全）。
 */
void telemetry_store_push_live(const telemetry_metrics_t *metrics);

/**
 * @brief 记录一次协议校验或格式错误。
 */
void telemetry_store_record_rx_error(void);

/**
 * @brief 手动切换是否强制演示模式（关闭强制演示时若无 USB 数据则进入离线等待）。
 */
void telemetry_store_set_demo_forced(bool enable);

/**
 * @brief 由 UI 定时节拍调用（建议 30Hz，约 33ms 一次），推进平滑阻尼插值与历史曲线。
 */
void telemetry_store_tick(float dt_sec);

/**
 * @brief 读取当前完整快照（线程安全）。
 */
void telemetry_store_get_snapshot(telemetry_snapshot_t *out_snap);

/**
 * @brief 设置主题信号色与 CPU/GPU 温控红警阈值（线程安全）。
 */
void telemetry_store_set_theme(uint32_t accent_rgb, uint8_t cpu_alert_c, uint8_t gpu_alert_c);

/**
 * @brief 设置上位机自动识别的 CPU/GPU 铭牌文本（线程安全）。
 */
void telemetry_store_set_nameplates(const char *cpu_short, const char *cpu_full,
                                    const char *gpu_short, const char *gpu_full);

#ifdef __cplusplus
}
#endif
