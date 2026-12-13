// -*- coding: utf-8 -*-
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include "esp_err.h"
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

#define GALLERY_MAX_SLOTS  10U
#define GALLERY_CLIP_SLOT  255U // 7MB FATFS 动态 MJPEG 循环海报槽位 (/storage/clip.mjp)

typedef struct {
    bool synced;
    uint16_t year;
    uint8_t month;
    uint8_t day;
    uint8_t hour;
    uint8_t minute;
    uint8_t second;
    uint8_t wday; // 0=SUN .. 6=SAT
} gallery_time_t;

typedef struct {
    bool mounted;
    uint16_t slot_mask;     // bit i = slot i (/storage/p<i>.jpg) exists
    uint8_t slot_count;
    uint8_t last_uploaded;  // recently uploaded slot (0..9 or GALLERY_CLIP_SLOT)
    bool has_clip;          // /storage/clip.mjp 动态海报是否存在
    uint16_t clip_frames;   // 动态海报总帧数
    uint16_t clip_fps;      // 动态海报帧率 (1..30)
    uint32_t version;       // bumps on upload / delete
} gallery_info_t;

typedef void (*gallery_reply_fn_t)(const char *text, size_t len);
typedef void (*gallery_progress_fn_t)(bool active, uint8_t pct, const char *status_text);
typedef void (*gallery_uploaded_fn_t)(uint8_t slot);

esp_err_t gallery_store_init(void);

void gallery_upload_init(gallery_reply_fn_t reply_fn,
                         gallery_progress_fn_t progress_fn,
                         gallery_uploaded_fn_t uploaded_fn);

void gallery_store_set_time(uint16_t year, uint8_t mon, uint8_t day,
                            uint8_t hour, uint8_t min, uint8_t sec, uint8_t wday);

void gallery_store_get_time(gallery_time_t *out);
void gallery_store_get_info(gallery_info_t *out);

/**
 * @brief 为外部模块（如 AUD 专辑封面）分配 DMA 对齐的硬件 JPEG RGB565 输出缓冲。
 */
uint8_t *gallery_hw_jpeg_alloc_output(size_t bytes, size_t *out_cap);

/**
 * @brief 使用 ESP32-P4 硬件 JPEG 引擎直接解码内存中的 JPEG（仅 LVGL 线程调用）。
 */
bool gallery_hw_jpeg_decode_mem(const uint8_t *jpg_data, size_t jpg_len,
                                uint8_t *out_rgb565, size_t out_cap,
                                uint16_t max_w, uint16_t max_h,
                                lv_image_dsc_t *out_dsc);

/**
 * @brief 解码静态槽位 0..9 到 PSRAM RGB565 缓冲（仅 LVGL 线程调用）。
 */
bool gallery_store_decode_slot(uint8_t slot, lv_image_dsc_t *out_dsc);

/**
 * @brief 将 /storage/clip.mjp 预载入 PSRAM 并逐帧硬件解码（零 Flash 读延迟，仅 LVGL 线程调用）。
 */
bool gallery_clip_prepare(uint16_t *out_frames, uint16_t *out_fps);
bool gallery_clip_decode_frame(uint16_t frame_idx, lv_image_dsc_t *out_dsc);
void gallery_clip_release_ram(void);
void gallery_clip_delete(void);

/**
 * @brief 启动高速 4KB ACK 流控 + SHA-256 校验的 USB 上传（slot 0..9 为海报，GALLERY_CLIP_SLOT 为动态壁纸）。
 */
bool gallery_upload_begin(uint8_t slot, uint32_t total_size, const char *sha256_hex);
bool gallery_upload_is_active(void);
void gallery_upload_feed_bytes(const uint8_t *data, size_t len);

void gallery_store_delete_slot(uint8_t slot);
void gallery_store_clear_all(void);

#ifdef __cplusplus
}
#endif
