// -*- coding: utf-8 -*-
#include "audio_store.h"

#include <math.h>
#include <stdatomic.h>
#include <string.h>

#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/portmacro.h"

static const char *TAG = "audio_store";

#define AUDIO_LIVE_TIMEOUT_MS 1500U
#define LOCAL_VOL_HOLD_US     400000LL
#define AUDIO_RX_TIMEOUT_US   2500000LL

typedef enum {
    AUDIO_RX_NONE = 0,
    AUDIO_RX_ART  = 1,
    AUDIO_RX_NP   = 2,
} audio_rx_kind_t;

static portMUX_TYPE s_lock = portMUX_INITIALIZER_UNLOCKED;
static audio_snapshot_t s_snap = {0};
static float s_target_bands[AUDIO_BAND_COUNT] = {0};
static float s_target_vu_l = 0.0f;
static float s_target_vu_r = 0.0f;
static float s_peak_hold_t[AUDIO_BAND_COUNT] = {0};
static float s_vu_hold_l = 0.0f;
static float s_vu_hold_r = 0.0f;
static int64_t s_last_spec_us = 0;
static int64_t s_local_vol_until_us = 0;
static float s_demo_t = 0.0f;

static audio_reply_fn_t s_reply_fn = NULL;

// PSRAM 媒体二进制缓冲：接收中转区 + 已提交专辑封面 JPEG + 已提交 CJK A4 位图
static uint8_t *s_rx_stage = NULL;
static uint8_t *s_art_jpg = NULL;
static size_t s_art_jpg_len = 0;
static uint8_t *s_np_a4 = NULL;
static uint16_t s_np_w = AUDIO_NP_BMP_W;
static uint16_t s_np_h = AUDIO_NP_BMP_H;

static atomic_int s_rx_kind = AUDIO_RX_NONE;
static uint32_t s_rx_need = 0;
static uint32_t s_rx_have = 0;
static uint16_t s_rx_w = 0;
static uint16_t s_rx_h = 0;
static int64_t s_rx_last_us = 0;

static void reply_str(const char *s)
{
    if (s_reply_fn != NULL && s != NULL) {
        s_reply_fn(s, strlen(s));
    }
}

static bool ensure_psram_buffers(void)
{
    if (s_rx_stage == NULL) {
        s_rx_stage = (uint8_t *)heap_caps_malloc(AUDIO_ART_MAX_BYTES, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
    }
    if (s_art_jpg == NULL) {
        s_art_jpg = (uint8_t *)heap_caps_malloc(AUDIO_ART_MAX_BYTES, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
    }
    if (s_np_a4 == NULL) {
        s_np_a4 = (uint8_t *)heap_caps_malloc(AUDIO_NP_BMP_A4_BYTES, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
    }
    return (s_rx_stage != NULL && s_art_jpg != NULL && s_np_a4 != NULL);
}

static void copy_str_safe(char *dst, size_t dst_sz, const char *src, const char *fallback)
{
    if (dst_sz == 0) {
        return;
    }
    const char *use = (src != NULL && src[0] != '\0') ? src : fallback;
    if (use == NULL) {
        dst[0] = '\0';
        return;
    }
    size_t n = strlen(use);
    if (n >= dst_sz) {
        n = dst_sz - 1;
    }
    memcpy(dst, use, n);
    dst[n] = '\0';
}

static inline float clamp01(float v)
{
    return v < 0.0f ? 0.0f : (v > 1.0f ? 1.0f : v);
}

void audio_store_init(void)
{
    (void)ensure_psram_buffers();

    portENTER_CRITICAL(&s_lock);
    memset(&s_snap, 0, sizeof(s_snap));
    memset(s_target_bands, 0, sizeof(s_target_bands));
    memset(s_peak_hold_t, 0, sizeof(s_peak_hold_t));
    s_target_vu_l = 0.0f;
    s_target_vu_r = 0.0f;
    s_vu_hold_l = 0.0f;
    s_vu_hold_r = 0.0f;
    s_last_spec_us = 0;
    s_local_vol_until_us = 0;
    s_demo_t = 0.0f;
    s_art_jpg_len = 0;
    s_np_w = AUDIO_NP_BMP_W;
    s_np_h = AUDIO_NP_BMP_H;

    s_snap.volume_pct = 50;
    copy_str_safe(s_snap.title, sizeof(s_snap.title), NULL, "AUDIO STANDBY");
    copy_str_safe(s_snap.artist, sizeof(s_snap.artist), NULL, "PLAY MEDIA ON PC");
    copy_str_safe(s_snap.source, sizeof(s_snap.source), NULL, "WASAPI");
    s_snap.media_version = 1;
    portEXIT_CRITICAL(&s_lock);

    atomic_store(&s_rx_kind, AUDIO_RX_NONE);
}

void audio_store_set_reply_cb(audio_reply_fn_t reply_fn)
{
    s_reply_fn = reply_fn;
}

void audio_store_push_spectrum(const uint8_t bands_0_35[AUDIO_BAND_COUNT],
                               uint8_t peak_l_0_100, uint8_t peak_r_0_100,
                               uint8_t vol_0_100, bool muted)
{
    if (bands_0_35 == NULL) {
        return;
    }
    const int64_t now = esp_timer_get_time();
    portENTER_CRITICAL(&s_lock);
    for (int i = 0; i < AUDIO_BAND_COUNT; i++) {
        uint8_t b = bands_0_35[i];
        if (b > 35U) b = 35U;
        s_target_bands[i] = (float)b / 35.0f;
    }
    s_target_vu_l = clamp01((float)peak_l_0_100 / 100.0f);
    s_target_vu_r = clamp01((float)peak_r_0_100 / 100.0f);
    if (now >= s_local_vol_until_us) {
        s_snap.volume_pct = vol_0_100 > 100U ? 100U : vol_0_100;
        s_snap.muted = muted;
    }
    s_snap.live = true;
    s_last_spec_us = now;
    portEXIT_CRITICAL(&s_lock);
}

void audio_store_push_media(bool playing, uint32_t pos_sec, uint32_t dur_sec,
                            const char *title, const char *artist, const char *source)
{
    portENTER_CRITICAL(&s_lock);
    s_snap.playing = playing;
    s_snap.pos_sec = pos_sec;
    s_snap.dur_sec = dur_sec;
    copy_str_safe(s_snap.title, sizeof(s_snap.title), title, playing ? "NOW PLAYING" : "AUDIO STANDBY");
    copy_str_safe(s_snap.artist, sizeof(s_snap.artist), artist, "SYSTEM AUDIO");
    copy_str_safe(s_snap.source, sizeof(s_snap.source), source, "WASAPI");
    s_snap.media_version++;
    portEXIT_CRITICAL(&s_lock);
}

void audio_store_set_local_volume(uint8_t vol_0_100)
{
    const int64_t now = esp_timer_get_time();
    portENTER_CRITICAL(&s_lock);
    s_snap.volume_pct = vol_0_100 > 100U ? 100U : vol_0_100;
    if (vol_0_100 > 0) {
        s_snap.muted = false;
    }
    s_local_vol_until_us = now + LOCAL_VOL_HOLD_US;
    portEXIT_CRITICAL(&s_lock);
}

void audio_store_toggle_local_mute(void)
{
    const int64_t now = esp_timer_get_time();
    portENTER_CRITICAL(&s_lock);
    s_snap.muted = !s_snap.muted;
    s_local_vol_until_us = now + LOCAL_VOL_HOLD_US;
    portEXIT_CRITICAL(&s_lock);
}

void audio_store_toggle_local_play(void)
{
    portENTER_CRITICAL(&s_lock);
    s_snap.playing = !s_snap.playing;
    s_snap.media_version++;
    portEXIT_CRITICAL(&s_lock);
}

bool audio_store_rx_begin_art(uint32_t total_size)
{
    if (total_size < 128U || total_size > AUDIO_ART_MAX_BYTES || !ensure_psram_buffers()) {
        reply_str("$ART_ERR\n");
        return false;
    }
    s_rx_need = total_size;
    s_rx_have = 0;
    s_rx_last_us = esp_timer_get_time();
    atomic_store(&s_rx_kind, AUDIO_RX_ART);
    reply_str("$ART_READY\n");
    return true;
}

bool audio_store_rx_begin_np_bmp(uint16_t w, uint16_t h, uint32_t total_size)
{
    if (w == 0 || h == 0 || w > AUDIO_NP_BMP_W || h > AUDIO_NP_BMP_H ||
        (w & 1U) != 0 || total_size != ((uint32_t)w * (uint32_t)h) / 2U ||
        total_size > AUDIO_NP_BMP_A4_BYTES || !ensure_psram_buffers()) {
        reply_str("$NP_ERR\n");
        return false;
    }
    s_rx_w = w;
    s_rx_h = h;
    s_rx_need = total_size;
    s_rx_have = 0;
    s_rx_last_us = esp_timer_get_time();
    atomic_store(&s_rx_kind, AUDIO_RX_NP);
    reply_str("$NP_READY\n");
    return true;
}

void audio_store_clear_art(void)
{
    portENTER_CRITICAL(&s_lock);
    s_art_jpg_len = 0;
    s_snap.has_art = false;
    s_snap.art_version++;
    portEXIT_CRITICAL(&s_lock);
}

void audio_store_clear_np_bmp(void)
{
    portENTER_CRITICAL(&s_lock);
    s_snap.has_np_bmp = false;
    s_snap.np_bmp_version++;
    portEXIT_CRITICAL(&s_lock);
}

bool audio_store_rx_is_active(void)
{
    const int k = atomic_load(&s_rx_kind);
    if (k == AUDIO_RX_NONE) {
        return false;
    }
    if (esp_timer_get_time() - s_rx_last_us > AUDIO_RX_TIMEOUT_US) {
        ESP_LOGW(TAG, "音频二进制接收超时，自动复位通道 (%lu/%lu B)",
                 (unsigned long)s_rx_have, (unsigned long)s_rx_need);
        atomic_store(&s_rx_kind, AUDIO_RX_NONE);
        return false;
    }
    return true;
}

void audio_store_rx_feed_bytes(const uint8_t *data, size_t len)
{
    const int kind = atomic_load(&s_rx_kind);
    if (kind == AUDIO_RX_NONE || data == NULL || len == 0 || s_rx_stage == NULL) {
        return;
    }
    s_rx_last_us = esp_timer_get_time();

    const uint32_t rem = (s_rx_need > s_rx_have) ? (s_rx_need - s_rx_have) : 0U;
    const size_t take = (len < rem) ? len : (size_t)rem;
    if (take > 0) {
        memcpy(s_rx_stage + s_rx_have, data, take);
        s_rx_have += (uint32_t)take;
    }

    if (s_rx_have >= s_rx_need) {
        atomic_store(&s_rx_kind, AUDIO_RX_NONE);
        if (kind == AUDIO_RX_ART) {
            portENTER_CRITICAL(&s_lock);
            memcpy(s_art_jpg, s_rx_stage, s_rx_need);
            s_art_jpg_len = s_rx_need;
            s_snap.has_art = true;
            s_snap.art_version++;
            portEXIT_CRITICAL(&s_lock);
            reply_str("$ART_OK\n");
        } else if (kind == AUDIO_RX_NP) {
            portENTER_CRITICAL(&s_lock);
            memcpy(s_np_a4, s_rx_stage, s_rx_need);
            s_np_w = s_rx_w;
            s_np_h = s_rx_h;
            s_snap.has_np_bmp = true;
            s_snap.np_bmp_version++;
            portEXIT_CRITICAL(&s_lock);
            reply_str("$NP_OK\n");
        }
    }
}

bool audio_store_copy_art_jpeg(uint8_t *dst, size_t cap, size_t *out_len, uint32_t *out_ver)
{
    if (dst == NULL || out_len == NULL || s_art_jpg == NULL) {
        return false;
    }
    bool ok = false;
    portENTER_CRITICAL(&s_lock);
    if (s_snap.has_art && s_art_jpg_len > 0 && s_art_jpg_len <= cap) {
        memcpy(dst, s_art_jpg, s_art_jpg_len);
        *out_len = s_art_jpg_len;
        if (out_ver != NULL) *out_ver = s_snap.art_version;
        ok = true;
    }
    portEXIT_CRITICAL(&s_lock);
    return ok;
}

bool audio_store_build_np_bmp_a8(uint8_t *out_a8, size_t cap, lv_image_dsc_t *out_dsc, uint32_t *out_ver)
{
    if (out_a8 == NULL || out_dsc == NULL || s_np_a4 == NULL) {
        return false;
    }
    uint16_t w = 0, h = 0;
    uint32_t ver = 0;
    bool has = false;

    portENTER_CRITICAL(&s_lock);
    has = s_snap.has_np_bmp;
    w = s_np_w;
    h = s_np_h;
    ver = s_snap.np_bmp_version;
    const size_t pixels = (size_t)w * (size_t)h;
    if (has && pixels > 0 && pixels <= cap && (pixels / 2U) <= AUDIO_NP_BMP_A4_BYTES) {
        const size_t nbytes = pixels / 2U;
        for (size_t i = 0; i < nbytes; i++) {
            const uint8_t b = s_np_a4[i];
            out_a8[i * 2U]      = (uint8_t)((b >> 4) * 17U);
            out_a8[i * 2U + 1U] = (uint8_t)((b & 0x0FU) * 17U);
        }
    } else {
        has = false;
    }
    portEXIT_CRITICAL(&s_lock);

    if (!has) {
        return false;
    }

    memset(out_dsc, 0, sizeof(*out_dsc));
    out_dsc->header.magic = LV_IMAGE_HEADER_MAGIC;
    out_dsc->header.cf = LV_COLOR_FORMAT_A8;
    out_dsc->header.w = w;
    out_dsc->header.h = h;
    out_dsc->header.stride = w;
    out_dsc->data_size = (uint32_t)w * (uint32_t)h;
    out_dsc->data = out_a8;
    if (out_ver != NULL) *out_ver = ver;
    return true;
}

void audio_store_tick(float dt_sec, bool demo_mode)
{
    if (dt_sec <= 0.0f || dt_sec > 0.25f) {
        dt_sec = 0.0167f;
    }
    const int64_t now = esp_timer_get_time();
    const float attack = 1.0f - expf(-dt_sec / 0.022f);
    const float decay = 1.0f - expf(-dt_sec / 0.115f);
    const float vu_attack = 1.0f - expf(-dt_sec / 0.025f);
    const float vu_decay = 1.0f - expf(-dt_sec / 0.160f);

    portENTER_CRITICAL(&s_lock);
    s_demo_t += dt_sec;

    const bool has_live_recent = (s_last_spec_us > 0) &&
                                 ((uint32_t)((now - s_last_spec_us) / 1000LL) <= AUDIO_LIVE_TIMEOUT_MS);
    s_snap.live = has_live_recent;
    s_snap.age_ms = (s_last_spec_us > 0) ? (uint32_t)((now - s_last_spec_us) / 1000LL) : 0U;

    if (!has_live_recent) {
        if (demo_mode) {
            const float beat = 0.55f + 0.45f * powf(0.5f + 0.5f * sinf(s_demo_t * 6.2f), 2.0f);
            for (int i = 0; i < AUDIO_BAND_COUNT; i++) {
                const float x = (float)i / (float)(AUDIO_BAND_COUNT - 1);
                const float env = expf(-x * 1.15f) * 0.72f + 0.28f * sinf(x * 3.14159f);
                const float mod = 0.52f + 0.48f * sinf(s_demo_t * (3.1f + (float)i * 0.29f) + (float)i * 0.65f);
                s_target_bands[i] = clamp01(env * mod * beat * 1.12f);
            }
            s_target_vu_l = clamp01(0.28f + 0.56f * beat * (0.75f + 0.25f * sinf(s_demo_t * 4.7f)));
            s_target_vu_r = clamp01(0.26f + 0.56f * beat * (0.75f + 0.25f * cosf(s_demo_t * 4.3f)));
        } else {
            for (int i = 0; i < AUDIO_BAND_COUNT; i++) {
                s_target_bands[i] = 0.0f;
            }
            s_target_vu_l = 0.0f;
            s_target_vu_r = 0.0f;
        }
    }

    for (int i = 0; i < AUDIO_BAND_COUNT; i++) {
        const float tgt = s_target_bands[i];
        float cur = s_snap.bands[i];
        cur += (tgt - cur) * ((tgt > cur) ? attack : decay);
        if (cur < 0.004f) cur = 0.0f;
        s_snap.bands[i] = cur;

        if (cur >= s_snap.peaks[i]) {
            s_snap.peaks[i] = cur;
            s_peak_hold_t[i] = 0.28f;
        } else if (s_peak_hold_t[i] > 0.0f) {
            s_peak_hold_t[i] -= dt_sec;
        } else {
            s_snap.peaks[i] -= dt_sec * 0.78f;
            if (s_snap.peaks[i] < cur) {
                s_snap.peaks[i] = cur;
            }
        }
    }

    s_snap.vu_l += (s_target_vu_l - s_snap.vu_l) * ((s_target_vu_l > s_snap.vu_l) ? vu_attack : vu_decay);
    s_snap.vu_r += (s_target_vu_r - s_snap.vu_r) * ((s_target_vu_r > s_snap.vu_r) ? vu_attack : vu_decay);
    if (s_snap.vu_l < 0.003f) s_snap.vu_l = 0.0f;
    if (s_snap.vu_r < 0.003f) s_snap.vu_r = 0.0f;

    if (s_snap.vu_l >= s_snap.peak_l) {
        s_snap.peak_l = s_snap.vu_l;
        s_vu_hold_l = 0.42f;
    } else if (s_vu_hold_l > 0.0f) {
        s_vu_hold_l -= dt_sec;
    } else {
        s_snap.peak_l -= dt_sec * 0.55f;
        if (s_snap.peak_l < s_snap.vu_l) s_snap.peak_l = s_snap.vu_l;
    }

    if (s_snap.vu_r >= s_snap.peak_r) {
        s_snap.peak_r = s_snap.vu_r;
        s_vu_hold_r = 0.42f;
    } else if (s_vu_hold_r > 0.0f) {
        s_vu_hold_r -= dt_sec;
    } else {
        s_snap.peak_r -= dt_sec * 0.55f;
        if (s_snap.peak_r < s_snap.vu_r) s_snap.peak_r = s_snap.vu_r;
    }

    portEXIT_CRITICAL(&s_lock);
}

void audio_store_get_snapshot(audio_snapshot_t *out_snap)
{
    if (out_snap == NULL) {
        return;
    }
    portENTER_CRITICAL(&s_lock);
    *out_snap = s_snap;
    portEXIT_CRITICAL(&s_lock);
}
