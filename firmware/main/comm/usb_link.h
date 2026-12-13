// -*- coding: utf-8 -*-
#pragma once

#include <stddef.h>
#include "esp_err.h"

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @brief 启动开发板丝印 "USB" 口的 TinyUSB CDC ACM 虚拟串口，接收电脑端硬件监控数据。
 */
esp_err_t usb_link_init(void);

/**
 * @brief 通过 USB CDC 发送响应文本（如 $PONG 握手包）。
 */
void usb_link_send(const char *data, size_t len);

/**
 * @brief 软重启前冲刷 CDC 发送队列并主动断开 USB D+ 上拉，避免 Windows usbser.sys 残留句柄。
 */
void usb_link_prepare_reboot(void);

#ifdef __cplusplus
}
#endif
