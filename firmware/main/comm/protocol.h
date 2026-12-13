// -*- coding: utf-8 -*-
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*protocol_reply_fn_t)(const char *text, size_t len);
typedef void (*protocol_page_req_fn_t)(uint8_t face_idx);
typedef void (*protocol_mode_req_fn_t)(uint8_t mode_idx);
typedef void (*protocol_brightness_req_fn_t)(uint8_t percent);
typedef void (*protocol_theme_req_fn_t)(void);
typedef void (*protocol_sleep_req_fn_t)(bool sleep);
typedef void (*protocol_rot180_req_fn_t)(bool rot180);
typedef void (*protocol_light_req_fn_t)(bool light);
typedef void (*protocol_lock_req_fn_t)(bool locked);
typedef void (*protocol_ota_begin_fn_t)(uint32_t total_size, const char *sha256_hex);
typedef void (*protocol_gal_put_fn_t)(uint8_t slot, uint32_t total_size, const char *sha256_hex);
typedef void (*protocol_live_rx_fn_t)(void);

typedef struct {
    protocol_reply_fn_t on_reply;
    protocol_page_req_fn_t on_page_req;
    protocol_mode_req_fn_t on_mode_req;
    protocol_brightness_req_fn_t on_brightness_req;
    void (*on_dim_req)(bool dim);
    protocol_theme_req_fn_t on_theme_req;
    protocol_sleep_req_fn_t on_sleep_req;
    protocol_rot180_req_fn_t on_rot180_req;
    protocol_light_req_fn_t on_light_req;
    protocol_lock_req_fn_t on_lock_req;
    protocol_ota_begin_fn_t on_ota_begin;
    protocol_gal_put_fn_t on_gal_put;
    protocol_live_rx_fn_t on_live_rx;
} protocol_callbacks_t;

void protocol_init(const protocol_callbacks_t *cbs);

/**
 * @brief 向协议解析器喂入来自 USB/UART 的原始字节流（自动按行切分并验证 XOR 校验）。
 */
void protocol_feed_bytes(const uint8_t *data, size_t len);

#ifdef __cplusplus
}
#endif
