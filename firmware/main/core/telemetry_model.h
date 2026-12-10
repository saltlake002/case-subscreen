// -*- coding: utf-8 -*-
#pragma once

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define TELEMETRY_HISTORY_LEN 60

typedef enum {
    TELEMETRY_MODE_DEMO = 0,     // 离线演示模式（未连电脑或手动开启）
    TELEMETRY_MODE_LIVE = 1,     // 实时 USB 监控模式
    TELEMETRY_MODE_OFFLINE = 2,  // 已退出演示且超过 5 秒未收到电脑数据
} telemetry_mode_t;

typedef struct {
    float cpu_usage;       // % (0..100)
    float cpu_temp;        // °C
    float cpu_clock_mhz;   // MHz
    float cpu_power_w;     // W

    float gpu_usage;       // % (0..100)
    float gpu_temp;        // °C
    float gpu_clock_mhz;   // MHz
    float gpu_power_w;     // W
    float vram_used_gb;    // GB
    float vram_total_gb;   // GB

    float ram_used_gb;     // GB
    float ram_total_gb;    // GB

    float fps;             // 实时 FPS（<=0 表示当前无游戏运行）
    float fps_1p_low;      // 1% Low FPS（<=0 表示无效）
} telemetry_metrics_t;

typedef struct {
    telemetry_mode_t mode;
    bool demo_forced;
    uint32_t rx_packets;
    uint32_t rx_errors;
    uint32_t age_ms;       // 距上一次收到真实 USB 数据包的毫秒数
    telemetry_metrics_t raw;
    telemetry_metrics_t smooth;
    int16_t hist_cpu_usage[TELEMETRY_HISTORY_LEN];
    int16_t hist_gpu_usage[TELEMETRY_HISTORY_LEN];
    int16_t hist_cpu_temp[TELEMETRY_HISTORY_LEN];
    int16_t hist_gpu_temp[TELEMETRY_HISTORY_LEN];
    uint32_t hist_version; // 每次历史推进自增，UI 仅在变化时更新曲线，避免无效重绘
} telemetry_snapshot_t;

#ifdef __cplusplus
}
#endif
