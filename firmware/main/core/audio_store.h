// -*- coding: utf-8 -*-
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include "lvgl.h"

#ifdef __cplusplus
extern "C" {
#endif

#define AUDIO_BAND_COUNT       32
#define AUDIO_ART_MAX_BYTES    (32U * 1024U)
#define AUDIO_NP_BMP_W         216U
#define AUDIO_NP_BMP_H         72U
#define AUDIO_NP_BMP_A4_BYTES  ((AUDIO_NP_BMP_W * AUDIO_NP_BMP_H) / 2U) // 7776 B

typedef void (*audio_reply_fn_t)(const char *text, size_t len);

typedef struct {
    bool live;              // 近期收到过 PC 音频帧
    bool playing;           // 当前媒体会话是否正在播放
    bool muted;             // 系统主输出是否静音
    uint8_t volume_pct;     // 0..100 系统主音量
    uint32_t pos_sec;       // 当前曲目播放进度（秒）
    uint32_t dur_sec;       // 当前曲目总时长（秒）
    float bands[AUDIO_BAND_COUNT]; // 0.0..1.0 平滑 32 段频谱
    float peaks[AUDIO_BAND_COUNT]; // 0.0..1.0 峰值保持红点（重力下落）
    float vu_l;             // 0.0..1.0 左声道平滑电平
    float vu_r;             // 0.0..1.0 右声道平滑电平
    float peak_l;           // 0.0..1.0 左声道峰值保持
    float peak_r;           // 0.0..1.0 右声道峰值保持
    char title[64];         // ASCII 安全曲目标题
    char artist[48];        // ASCII 安全艺人名
    char source[24];        // 播放源名称（SPOTIFY / NETEASE / WASAPI 等）
    uint32_t media_version; // 曲目/进度元数据版本号
    bool has_art;           // 是否已收到有效 SMTC 专辑封面 JPEG
    uint32_t art_version;   // 专辑封面版本号
    bool has_np_bmp;        // 是否已收到 DirectWrite 中/日/韩歌名位图
    uint32_t np_bmp_version;// 歌名位图版本号
    uint32_t age_ms;        // 距离上一帧音频包的毫秒数
} audio_snapshot_t;

void audio_store_init(void);
void audio_store_set_reply_cb(audio_reply_fn_t reply_fn);

void audio_store_push_spectrum(const uint8_t bands_0_35[AUDIO_BAND_COUNT],
                               uint8_t peak_l_0_100, uint8_t peak_r_0_100,
                               uint8_t vol_0_100, bool muted);

void audio_store_push_media(bool playing, uint32_t pos_sec, uint32_t dur_sec,
                            const char *title, const char *artist, const char *source);

void audio_store_set_local_volume(uint8_t vol_0_100);
void audio_store_toggle_local_mute(void);
void audio_store_toggle_local_play(void);

// USB-CDC 轻量二进制通道：专辑封面 JPEG ($ART_PUT) 与 DirectWrite 歌名 A4 位图 ($NP_BMP)
bool audio_store_rx_begin_art(uint32_t total_size);
bool audio_store_rx_begin_np_bmp(uint16_t w, uint16_t h, uint32_t total_size);
void audio_store_clear_art(void);
void audio_store_clear_np_bmp(void);
bool audio_store_rx_is_active(void);
void audio_store_rx_feed_bytes(const uint8_t *data, size_t len);

// LVGL 线程读取已提交的封面 JPEG 与 A8 抗锯齿歌名位图
bool audio_store_copy_art_jpeg(uint8_t *dst, size_t cap, size_t *out_len, uint32_t *out_ver);
bool audio_store_build_np_bmp_a8(uint8_t *out_a8, size_t cap, lv_image_dsc_t *out_dsc, uint32_t *out_ver);

void audio_store_tick(float dt_sec, bool demo_mode);
void audio_store_get_snapshot(audio_snapshot_t *out_snap);

#ifdef __cplusplus
}
#endif
