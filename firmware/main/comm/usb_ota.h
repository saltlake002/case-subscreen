// -*- coding: utf-8 -*-
// 免拔线 USB 2.0 高速 CDC 分区 OTA 引擎（4KB 流控分块 + 硬件 SHA-256 校验 + 失败自动回滚）
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*usb_ota_reply_fn_t)(const char *text, size_t len);
typedef void (*usb_ota_progress_fn_t)(bool active, uint8_t pct, const char *status_text);
typedef void (*usb_ota_pre_reboot_fn_t)(void);

void usb_ota_init(usb_ota_reply_fn_t reply_fn, usb_ota_progress_fn_t progress_fn);

/**
 * @brief 注册 OTA 完成、调用 esp_restart() 前的优雅卸载钩子（关背光降功耗 + 断开 USB）。
 */
void usb_ota_set_pre_reboot_cb(usb_ota_pre_reboot_fn_t fn);

/**
 * @brief 启动 USB OTA 会话（收到校验通过的 $OTA_BEGIN,<size>,<sha256> 后调用）。
 */
bool usb_ota_begin(uint32_t total_size, const char *expected_sha256_hex);

/**
 * @brief 当前是否处于二进制 OTA 接收态（为 true 时 usb_link 将 CDC 字节直接交给 usb_ota_feed_bytes）。
 */
bool usb_ota_is_active(void);

/**
 * @brief 喂入原始二进制固件块字节（在 TinyUSB RX 回调内零阻塞入缓冲，由独立 OTA 任务写 Flash）。
 */
void usb_ota_feed_bytes(const uint8_t *data, size_t len);

/** Confirm a pending image only after local self-tests, or try rollback. */
bool usb_ota_finish_boot(bool healthy);
bool usb_ota_boot_ready(void);

/**
 * @brief 获取当前运行的分区名（例如 "ota_0" / "ota_1" / "factory"）。
 */
const char *usb_ota_running_partition_label(void);

#ifdef __cplusplus
}
#endif
