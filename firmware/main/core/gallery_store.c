// -*- coding: utf-8 -*-
// 7MB FATFS 持久画廊仓库 + ESP32-P4 硬件 JPEG 解码引擎 + MJPEG 动态海报 + 高速 USB-CDC 上传 + 实时日历时钟

#include "gallery_store.h"

#include <stdatomic.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#include "driver/jpeg_decode.h"
#include "esp_check.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "esp_vfs_fat.h"
#include "freertos/FreeRTOS.h"
#include "freertos/portmacro.h"
#include "freertos/task.h"
#include "psa/crypto.h"
#include "wear_levelling.h"

static const char *TAG = "gallery_store";

#define GALLERY_MOUNT_PATH  "/storage"
#define GAL_CHUNK_BYTES     4096U
#define GAL_TIMEOUT_MS      12000U
#define GAL_MAX_FILE_BYTES  (600U * 1024U)
#define GAL_MAX_CLIP_BYTES  (3584U * 1024U) // 3.5 MB 最大动态海报包
#define GAL_CLIP_MAX_FRAMES 128U
#define GAL_OUTBUF_BYTES    (448U * 1856U * 2U) // 16px 对齐 RGB565 输出缓冲 (~1.66MB PSRAM)
#define GAL_DMA_INBUF_BYTES (160U * 1024U)      // 复用 DMA 输入缓冲（避免每帧反复 malloc/free）

static portMUX_TYPE s_lock = portMUX_INITIALIZER_UNLOCKED;
static wl_handle_t s_wl_handle = WL_INVALID_HANDLE;
static jpeg_decoder_handle_t s_jpeg_dec = NULL;
static uint8_t *s_rgb565_buf = NULL;
static size_t s_rgb565_cap = 0;
static uint8_t *s_dma_in_buf = NULL;
static size_t s_dma_in_cap = 0;

// 动态 MJPEG 海报 PSRAM 缓存
static uint8_t *s_clip_psram = NULL;
static size_t s_clip_psram_sz = 0;
static uint16_t s_clip_loaded_frames = 0;
static uint16_t s_clip_loaded_fps = 12;
static uint32_t s_clip_off[GAL_CLIP_MAX_FRAMES];
static uint32_t s_clip_len[GAL_CLIP_MAX_FRAMES];

static gallery_info_t s_info = {0};

// 实时日历时钟锚点
static bool s_time_synced = false;
static gallery_time_t s_time_anchor = {0};
static int64_t s_time_anchor_us = 0;

// USB 二进制上传引擎状态
static gallery_reply_fn_t s_reply = NULL;
static gallery_progress_fn_t s_progress = NULL;
static gallery_uploaded_fn_t s_uploaded = NULL;
static atomic_bool s_up_active = false;
static TaskHandle_t s_up_worker = NULL;
static uint8_t s_chunk_buf[GAL_CHUNK_BYTES];
static volatile size_t s_chunk_need = 0;
static volatile size_t s_chunk_have = 0;
static atomic_bool s_chunk_ready = false;
static uint8_t s_up_slot = 0;
static uint32_t s_up_total = 0;
static uint8_t s_up_sha[32];

static inline uint16_t rd_le16(const uint8_t *p)
{
    return (uint16_t)((uint16_t)p[0] | ((uint16_t)p[1] << 8));
}

static inline uint32_t rd_le32(const uint8_t *p)
{
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

static void reply_str(const char *msg)
{
    if (s_reply != NULL && msg != NULL) {
        s_reply(msg, strlen(msg));
    }
}

static bool parse_sha256_hex(const char *hex, uint8_t out[32])
{
    if (hex == NULL || strlen(hex) != 64) return false;
    for (int i = 0; i < 32; i++) {
        int v[2];
        for (int j = 0; j < 2; j++) {
            const char c = hex[i * 2 + j];
            if (c >= '0' && c <= '9') v[j] = c - '0';
            else if (c >= 'A' && c <= 'F') v[j] = c - 'A' + 10;
            else if (c >= 'a' && c <= 'f') v[j] = c - 'a' + 10;
            else return false;
        }
        out[i] = (uint8_t)((v[0] << 4) | v[1]);
    }
    return true;
}

static void slot_path(uint8_t slot, char *buf, size_t sz, bool tmp)
{
    if (slot == GALLERY_CLIP_SLOT) {
        snprintf(buf, sz, "%s/clip.%s", GALLERY_MOUNT_PATH, tmp ? "tmp" : "mjp");
    } else {
        snprintf(buf, sz, "%s/p%u.%s", GALLERY_MOUNT_PATH, (unsigned)slot, tmp ? "tmp" : "jpg");
    }
}

// FAT does not replace an existing destination on rename. Keep a recoverable
// sibling until the new name is committed, including across an interrupted boot.
static void backup_path(uint8_t slot, char path[40])
{
    slot_path(slot, path, 40, false);
    strcpy(strrchr(path, '.'), ".bak");
}

static bool remove_if_present(const char *path)
{
    return unlink(path) == 0 || errno == ENOENT;
}

static bool recover_slot(uint8_t slot)
{
    char dst[40], bak[40];
    struct stat st;
    slot_path(slot, dst, sizeof(dst), false);
    backup_path(slot, bak);
    if (stat(bak, &st) != 0) return errno == ENOENT;
    if (stat(dst, &st) == 0) return remove_if_present(bak);
    return errno == ENOENT && rename(bak, dst) == 0;
}

static bool commit_slot(uint8_t slot, const char *tmp, const char *dst)
{
    char bak[40];
    backup_path(slot, bak);
    if (!recover_slot(slot)) return false;
    bool saved = rename(dst, bak) == 0;
    if (!saved && errno != ENOENT) return false;
    if (rename(tmp, dst) != 0) {
        if (saved && rename(bak, dst) != 0) ESP_LOGE(TAG, "恢复旧文件失败，保留 %s", bak);
        return false;
    }
    if (saved && !remove_if_present(bak)) ESP_LOGW(TAG, "待清理旧文件 %s", bak);
    return true;
}

static bool probe_clip_header(uint16_t *out_frames, uint16_t *out_fps)
{
    char path[40];
    slot_path(GALLERY_CLIP_SLOT, path, sizeof(path), false);
    struct stat st;
    if (stat(path, &st) != 0 || st.st_size < 16 || (uint32_t)st.st_size > GAL_MAX_CLIP_BYTES) {
        return false;
    }
    FILE *fp = fopen(path, "rb");
    if (fp == NULL) return false;
    uint8_t hdr[8] = {0};
    const size_t n = fread(hdr, 1, sizeof(hdr), fp);
    fclose(fp);
    if (n != sizeof(hdr) || memcmp(hdr, "MCLP", 4) != 0) {
        return false;
    }
    const uint16_t fps = rd_le16(hdr + 4);
    const uint16_t cnt = rd_le16(hdr + 6);
    if (fps < 1 || fps > 30 || cnt < 1 || cnt > GAL_CLIP_MAX_FRAMES) {
        return false;
    }
    if (out_frames) *out_frames = cnt;
    if (out_fps) *out_fps = fps;
    return true;
}

static void rescan_slots(void)
{
    uint16_t mask = 0;
    uint8_t count = 0;
    char path[40];
    struct stat st;
    for (uint8_t i = 0; i < GALLERY_MAX_SLOTS; i++) {
        slot_path(i, path, sizeof(path), false);
        if (stat(path, &st) == 0 && st.st_size >= 128 && (uint32_t)st.st_size <= GAL_MAX_FILE_BYTES) {
            mask |= (uint16_t)(1U << i);
            count++;
        }
    }
    uint16_t clip_frames = 0, clip_fps = 0;
    const bool has_clip = probe_clip_header(&clip_frames, &clip_fps);

    portENTER_CRITICAL(&s_lock);
    s_info.slot_mask = mask;
    s_info.slot_count = count;
    s_info.has_clip = has_clip;
    s_info.clip_frames = clip_frames;
    s_info.clip_fps = clip_fps;
    s_info.version++;
    portEXIT_CRITICAL(&s_lock);
}

static bool ensure_rgb565_buf(void)
{
    if (s_rgb565_buf != NULL) return true;
    const jpeg_decode_memory_alloc_cfg_t out_mem_cfg = {
        .buffer_direction = JPEG_DEC_ALLOC_OUTPUT_BUFFER,
    };
    s_rgb565_buf = (uint8_t *)jpeg_alloc_decoder_mem(GAL_OUTBUF_BYTES, &out_mem_cfg, &s_rgb565_cap);
    if (s_rgb565_buf == NULL) {
        ESP_LOGE(TAG, "申请 PSRAM JPEG 解码缓冲失败");
        return false;
    }
    return true;
}

static bool ensure_dma_in_buf(size_t need)
{
    if (s_dma_in_buf != NULL && s_dma_in_cap >= need) {
        return true;
    }
    if (s_dma_in_buf != NULL) {
        free(s_dma_in_buf);
        s_dma_in_buf = NULL;
        s_dma_in_cap = 0;
    }
    const size_t req = (need < GAL_DMA_INBUF_BYTES) ? GAL_DMA_INBUF_BYTES : need;
    const jpeg_decode_memory_alloc_cfg_t in_mem_cfg = {
        .buffer_direction = JPEG_DEC_ALLOC_INPUT_BUFFER,
    };
    s_dma_in_buf = (uint8_t *)jpeg_alloc_decoder_mem(req, &in_mem_cfg, &s_dma_in_cap);
    return (s_dma_in_buf != NULL && s_dma_in_cap >= need);
}

esp_err_t gallery_store_init(void)
{
    const esp_vfs_fat_mount_config_t mount_cfg = {
        .format_if_mount_failed = true,
        .max_files = 8,
        .allocation_unit_size = CONFIG_WL_SECTOR_SIZE,
    };
    esp_err_t err = esp_vfs_fat_spiflash_mount_rw_wl(GALLERY_MOUNT_PATH, "storage", &mount_cfg, &s_wl_handle);
    if (err != ESP_OK) {
        ESP_LOGE(TAG, "挂载 7MB storage FATFS 失败: %s", esp_err_to_name(err));
        return err;
    }

    for (int i = 0; i <= GALLERY_MAX_SLOTS; ++i) {
        uint8_t slot = i == GALLERY_MAX_SLOTS ? GALLERY_CLIP_SLOT : (uint8_t)i;
        char tmp[40];
        slot_path(slot, tmp, sizeof(tmp), true);
        if (!recover_slot(slot) || !remove_if_present(tmp)) return ESP_FAIL;
    }

    const jpeg_decode_engine_cfg_t dec_cfg = {
        .intr_priority = 0,
        .timeout_ms = 200,
        .flags = { .allow_pd = 0 },
    };
    err = jpeg_new_decoder_engine(&dec_cfg, &s_jpeg_dec);
    if (err != ESP_OK) {
        ESP_LOGW(TAG, "ESP32-P4 硬件 JPEG 引擎初始化失败: %s", esp_err_to_name(err));
        s_jpeg_dec = NULL;
    }

    portENTER_CRITICAL(&s_lock);
    s_info.mounted = true;
    portEXIT_CRITICAL(&s_lock);
    rescan_slots();

    gallery_info_t gi = {0};
    gallery_store_get_info(&gi);
    ESP_LOGI(TAG, "7MB 画廊存储就绪 (/storage): 已存 %u 张海报, 动态壁纸=%s(%u帧@%ufps), HW JPEG=%s",
             (unsigned)gi.slot_count, gi.has_clip ? "YES" : "NO",
             (unsigned)gi.clip_frames, (unsigned)gi.clip_fps,
             s_jpeg_dec != NULL ? "READY" : "OFF");
    return ESP_OK;
}

void gallery_upload_init(gallery_reply_fn_t reply_fn,
                         gallery_progress_fn_t progress_fn,
                         gallery_uploaded_fn_t uploaded_fn)
{
    s_reply = reply_fn;
    s_progress = progress_fn;
    s_uploaded = uploaded_fn;
}

void gallery_store_set_time(uint16_t year, uint8_t mon, uint8_t day,
                            uint8_t hour, uint8_t min, uint8_t sec, uint8_t wday)
{
    if (mon < 1 || mon > 12 || day < 1 || day > 31 || hour > 23 || min > 59 || sec > 59 || wday > 6) {
        return;
    }
    const int64_t now = esp_timer_get_time();
    portENTER_CRITICAL(&s_lock);
    s_time_synced = true;
    s_time_anchor.synced = true;
    s_time_anchor.year = year;
    s_time_anchor.month = mon;
    s_time_anchor.day = day;
    s_time_anchor.hour = hour;
    s_time_anchor.minute = min;
    s_time_anchor.second = sec;
    s_time_anchor.wday = wday;
    s_time_anchor_us = now;
    portEXIT_CRITICAL(&s_lock);
}

static uint8_t days_in_month(uint16_t y, uint8_t m)
{
    static const uint8_t tbl[12] = { 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31 };
    if (m < 1 || m > 12) return 30;
    if (m == 2 && ((y % 4 == 0 && y % 100 != 0) || (y % 400 == 0))) return 29;
    return tbl[m - 1];
}

void gallery_store_get_time(gallery_time_t *out)
{
    if (out == NULL) return;
    const int64_t now = esp_timer_get_time();
    bool synced = false;
    gallery_time_t base = {0};
    int64_t base_us = 0;

    portENTER_CRITICAL(&s_lock);
    synced = s_time_synced;
    base = s_time_anchor;
    base_us = s_time_anchor_us;
    portEXIT_CRITICAL(&s_lock);

    if (!synced) {
        const uint64_t up_s = (uint64_t)(now / 1000000LL);
        out->synced = false;
        out->year = 2026;
        out->month = 1;
        out->day = 1;
        out->hour = (uint8_t)((up_s / 3600ULL) % 24ULL);
        out->minute = (uint8_t)((up_s / 60ULL) % 60ULL);
        out->second = (uint8_t)(up_s % 60ULL);
        out->wday = 0;
        return;
    }

    uint64_t elapsed_s = (now > base_us) ? (uint64_t)((now - base_us) / 1000000LL) : 0ULL;
    uint32_t tod = (uint32_t)base.hour * 3600U + (uint32_t)base.minute * 60U + (uint32_t)base.second;
    uint64_t total_s = (uint64_t)tod + elapsed_s;
    uint32_t add_days = (uint32_t)(total_s / 86400ULL);
    uint32_t rem_s = (uint32_t)(total_s % 86400ULL);

    uint16_t y = base.year;
    uint8_t m = base.month;
    uint8_t d = base.day;
    uint8_t w = (uint8_t)((base.wday + add_days) % 7U);
    while (add_days > 0) {
        const uint8_t dim = days_in_month(y, m);
        if (d < dim) {
            d++;
        } else {
            d = 1;
            if (m < 12) {
                m++;
            } else {
                m = 1;
                y++;
            }
        }
        add_days--;
    }

    out->synced = true;
    out->year = y;
    out->month = m;
    out->day = d;
    out->hour = (uint8_t)(rem_s / 3600U);
    out->minute = (uint8_t)((rem_s % 3600U) / 60U);
    out->second = (uint8_t)(rem_s % 60U);
    out->wday = w;
}

void gallery_store_get_info(gallery_info_t *out)
{
    if (out == NULL) return;
    portENTER_CRITICAL(&s_lock);
    *out = s_info;
    portEXIT_CRITICAL(&s_lock);
}

uint8_t *gallery_hw_jpeg_alloc_output(size_t bytes, size_t *out_cap)
{
    const jpeg_decode_memory_alloc_cfg_t out_mem_cfg = {
        .buffer_direction = JPEG_DEC_ALLOC_OUTPUT_BUFFER,
    };
    size_t cap = 0;
    uint8_t *p = (uint8_t *)jpeg_alloc_decoder_mem(bytes, &out_mem_cfg, &cap);
    if (out_cap != NULL) *out_cap = cap;
    return p;
}

bool gallery_hw_jpeg_decode_mem(const uint8_t *jpg_data, size_t jpg_len,
                                uint8_t *out_rgb565, size_t out_cap,
                                uint16_t max_w, uint16_t max_h,
                                lv_image_dsc_t *out_dsc)
{
    if (s_jpeg_dec == NULL || jpg_data == NULL || jpg_len < 64 ||
        out_rgb565 == NULL || out_dsc == NULL) {
        return false;
    }
    if (!ensure_dma_in_buf(jpg_len)) {
        return false;
    }
    memcpy(s_dma_in_buf, jpg_data, jpg_len);

    jpeg_decode_picture_info_t pic = {0};
    if (jpeg_decoder_get_info(s_dma_in_buf, (uint32_t)jpg_len, &pic) != ESP_OK) {
        return false;
    }

    const uint32_t pad_w = (pic.width + 15U) & ~15U;
    const uint32_t pad_h = (pic.height + 15U) & ~15U;
    const uint32_t need_bytes = pad_w * pad_h * 2U;
    if (pic.width == 0 || pic.height == 0 || pic.width > max_w || pic.height > max_h ||
        need_bytes > out_cap) {
        return false;
    }

    const jpeg_decode_cfg_t cfg = {
        .output_format = JPEG_DECODE_OUT_FORMAT_RGB565,
        .rgb_order = JPEG_DEC_RGB_ELEMENT_ORDER_BGR,
        .conv_std = JPEG_YUV_RGB_CONV_STD_BT601,
    };
    uint32_t out_written = 0;
    if (jpeg_decoder_process(s_jpeg_dec, &cfg, s_dma_in_buf, (uint32_t)jpg_len,
                             out_rgb565, (uint32_t)out_cap, &out_written) != ESP_OK) {
        return false;
    }

    memset(out_dsc, 0, sizeof(*out_dsc));
    out_dsc->header.magic = LV_IMAGE_HEADER_MAGIC;
    out_dsc->header.cf = LV_COLOR_FORMAT_RGB565;
    out_dsc->header.w = (uint16_t)pic.width;
    out_dsc->header.h = (uint16_t)pic.height;
    out_dsc->header.stride = (uint16_t)(pad_w * 2U);
    out_dsc->data_size = need_bytes;
    out_dsc->data = out_rgb565;
    return true;
}

bool gallery_store_decode_slot(uint8_t slot, lv_image_dsc_t *out_dsc)
{
    if (out_dsc == NULL || slot >= GALLERY_MAX_SLOTS || s_jpeg_dec == NULL || !s_info.mounted) {
        return false;
    }

    char path[40];
    slot_path(slot, path, sizeof(path), false);
    struct stat st;
    if (stat(path, &st) != 0 || st.st_size < 128 || (uint32_t)st.st_size > GAL_MAX_FILE_BYTES) {
        return false;
    }
    if (!ensure_rgb565_buf() || !ensure_dma_in_buf((size_t)st.st_size)) {
        return false;
    }

    const size_t fsize = (size_t)st.st_size;
    FILE *fp = fopen(path, "rb");
    if (fp == NULL) return false;
    const size_t nread = fread(s_dma_in_buf, 1, fsize, fp);
    fclose(fp);
    if (nread != fsize) return false;

    jpeg_decode_picture_info_t pic = {0};
    if (jpeg_decoder_get_info(s_dma_in_buf, (uint32_t)fsize, &pic) != ESP_OK) {
        ESP_LOGW(TAG, "槽位 %u 非有效 JPEG 文件", (unsigned)slot);
        return false;
    }

    const uint32_t pad_w = (pic.width + 15U) & ~15U;
    const uint32_t pad_h = (pic.height + 15U) & ~15U;
    const uint32_t need_bytes = pad_w * pad_h * 2U;
    if (pic.width == 0 || pic.height == 0 || pic.width > 440U || pic.height > 1844U || need_bytes > s_rgb565_cap) {
        ESP_LOGW(TAG, "槽位 %u 尺寸超限: %lux%lu", (unsigned)slot, (unsigned long)pic.width, (unsigned long)pic.height);
        return false;
    }

    const jpeg_decode_cfg_t cfg = {
        .output_format = JPEG_DECODE_OUT_FORMAT_RGB565,
        .rgb_order = JPEG_DEC_RGB_ELEMENT_ORDER_BGR,
        .conv_std = JPEG_YUV_RGB_CONV_STD_BT601,
    };
    uint32_t out_written = 0;
    const esp_err_t derr = jpeg_decoder_process(s_jpeg_dec, &cfg, s_dma_in_buf, (uint32_t)fsize,
                                                s_rgb565_buf, (uint32_t)s_rgb565_cap, &out_written);
    if (derr != ESP_OK) {
        ESP_LOGE(TAG, "硬件 JPEG 解码槽位 %u 失败: %s", (unsigned)slot, esp_err_to_name(derr));
        return false;
    }

    memset(out_dsc, 0, sizeof(*out_dsc));
    out_dsc->header.magic = LV_IMAGE_HEADER_MAGIC;
    out_dsc->header.cf = LV_COLOR_FORMAT_RGB565;
    out_dsc->header.w = (uint16_t)pic.width;
    out_dsc->header.h = (uint16_t)pic.height;
    out_dsc->header.stride = (uint16_t)(pad_w * 2U);
    out_dsc->data_size = need_bytes;
    out_dsc->data = s_rgb565_buf;
    return true;
}

void gallery_clip_release_ram(void)
{
    if (s_clip_psram != NULL) {
        free(s_clip_psram);
        s_clip_psram = NULL;
    }
    s_clip_psram_sz = 0;
    s_clip_loaded_frames = 0;
}

bool gallery_clip_prepare(uint16_t *out_frames, uint16_t *out_fps)
{
    if (!s_info.mounted || s_jpeg_dec == NULL) return false;
    if (s_clip_psram != NULL && s_clip_loaded_frames > 0) {
        if (out_frames) *out_frames = s_clip_loaded_frames;
        if (out_fps) *out_fps = s_clip_loaded_fps;
        return true;
    }

    char path[40];
    slot_path(GALLERY_CLIP_SLOT, path, sizeof(path), false);
    struct stat st;
    if (stat(path, &st) != 0 || st.st_size < 16 || (uint32_t)st.st_size > GAL_MAX_CLIP_BYTES) {
        return false;
    }
    const size_t fsize = (size_t)st.st_size;
    uint8_t *buf = (uint8_t *)heap_caps_malloc(fsize, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
    if (buf == NULL) {
        ESP_LOGE(TAG, "PSRAM 分配动态海报缓存失败 (%u B)", (unsigned)fsize);
        return false;
    }

    FILE *fp = fopen(path, "rb");
    if (fp == NULL) {
        free(buf);
        return false;
    }
    const size_t nread = fread(buf, 1, fsize, fp);
    fclose(fp);
    if (nread != fsize || memcmp(buf, "MCLP", 4) != 0) {
        free(buf);
        return false;
    }

    const uint16_t fps = rd_le16(buf + 4);
    const uint16_t cnt = rd_le16(buf + 6);
    if (fps < 1 || fps > 30 || cnt < 1 || cnt > GAL_CLIP_MAX_FRAMES) {
        free(buf);
        return false;
    }

    size_t pos = 8;
    for (uint16_t i = 0; i < cnt; i++) {
        if (pos + 4 > fsize) {
            free(buf);
            return false;
        }
        const uint32_t flen = rd_le32(buf + pos);
        pos += 4;
        if (flen < 128 || flen > GAL_MAX_FILE_BYTES || pos + flen > fsize) {
            free(buf);
            return false;
        }
        s_clip_off[i] = (uint32_t)pos;
        s_clip_len[i] = flen;
        pos += flen;
    }

    s_clip_psram = buf;
    s_clip_psram_sz = fsize;
    s_clip_loaded_frames = cnt;
    s_clip_loaded_fps = fps;
    if (out_frames) *out_frames = cnt;
    if (out_fps) *out_fps = fps;
    ESP_LOGI(TAG, "动态海报已载入 PSRAM: %u 帧 @ %u fps (%u KB)",
             (unsigned)cnt, (unsigned)fps, (unsigned)(fsize / 1024U));
    return true;
}

bool gallery_clip_decode_frame(uint16_t frame_idx, lv_image_dsc_t *out_dsc)
{
    if (s_clip_psram == NULL || s_clip_loaded_frames == 0 || out_dsc == NULL) {
        return false;
    }
    const uint16_t idx = frame_idx % s_clip_loaded_frames;
    if (!ensure_rgb565_buf()) return false;
    return gallery_hw_jpeg_decode_mem(s_clip_psram + s_clip_off[idx], s_clip_len[idx],
                                      s_rgb565_buf, s_rgb565_cap, 440, 1844, out_dsc);
}

void gallery_store_list(void)
{
    gallery_info_t info;
    gallery_store_get_info(&info);
    if (!info.mounted || atomic_load(&s_up_active)) {
        reply_str("$GAL_ERR,NOT_READY\n");
        return;
    }
    // Treat even malformed files as occupied. Never silently overwrite them.
    unsigned mask = 0, clip = 0;
    for (int i = 0; i <= GALLERY_MAX_SLOTS; ++i) {
        char path[40];
        struct stat st;
        slot_path(i == GALLERY_MAX_SLOTS ? GALLERY_CLIP_SLOT : (uint8_t)i, path, sizeof(path), false);
        if (stat(path, &st) == 0) {
            if (i == GALLERY_MAX_SLOTS) clip = 1;
            else mask |= 1U << i;
        } else if (errno != ENOENT) {
            reply_str("$GAL_ERR,STAT\n");
            return;
        }
    }
    char msg[48];
    snprintf(msg, sizeof(msg), "$GAL_LIST,%u,%u\n", mask, clip);
    reply_str(msg);
}

static void gal_upload_worker(void *arg)
{
    (void)arg;
    psa_hash_operation_t hash_op = PSA_HASH_OPERATION_INIT;
    char tmp_path[40];
    char dst_path[40];
    slot_path(s_up_slot, tmp_path, sizeof(tmp_path), true);
    slot_path(s_up_slot, dst_path, sizeof(dst_path), false);
    const bool is_clip = (s_up_slot == GALLERY_CLIP_SLOT);

    FILE *fp = fopen(tmp_path, "wb");
    char msg[96];
    uint32_t received = 0;
    bool ok = false;

    if (fp == NULL) {
        reply_str("$GAL_ERR,OPEN_FAIL\n");
        goto cleanup;
    }
    if (psa_hash_setup(&hash_op, PSA_ALG_SHA_256) != PSA_SUCCESS) {
        reply_str("$GAL_ERR,SHA_INIT\n");
        goto cleanup;
    }

    s_chunk_have = 0;
    s_chunk_need = (s_up_total < GAL_CHUNK_BYTES) ? s_up_total : GAL_CHUNK_BYTES;
    atomic_store_explicit(&s_chunk_ready, false, memory_order_release);

    if (s_progress) {
        if (is_clip) {
            snprintf(msg, sizeof(msg), "LIVE CLIP READY");
        } else {
            snprintf(msg, sizeof(msg), "POSTER SLOT #%u READY", (unsigned)(s_up_slot + 1U));
        }
        s_progress(true, 0, msg);
    }
    snprintf(msg, sizeof(msg), "$GAL_READY,%u,%u\n", (unsigned)GAL_CHUNK_BYTES, (unsigned)s_up_slot);
    reply_str(msg);

    uint8_t last_pct = 255;
    while (received < s_up_total) {
        if (ulTaskNotifyTake(pdTRUE, pdMS_TO_TICKS(GAL_TIMEOUT_MS)) == 0) {
            reply_str("$GAL_ERR,TIMEOUT\n");
            goto cleanup;
        }
        if (!atomic_load_explicit(&s_chunk_ready, memory_order_acquire)) {
            continue;
        }
        const size_t n = s_chunk_need;
        if (fwrite(s_chunk_buf, 1, n, fp) != n) {
            reply_str("$GAL_ERR,WRITE_FAIL\n");
            goto cleanup;
        }
        if (psa_hash_update(&hash_op, s_chunk_buf, n) != PSA_SUCCESS) {
            reply_str("$GAL_ERR,SHA_UPDATE\n");
            goto cleanup;
        }
        received += (uint32_t)n;

        const uint32_t rem = s_up_total - received;
        s_chunk_have = 0;
        s_chunk_need = (rem < GAL_CHUNK_BYTES) ? rem : GAL_CHUNK_BYTES;
        atomic_store_explicit(&s_chunk_ready, false, memory_order_release);

        const uint8_t pct = (uint8_t)(((uint64_t)received * 100ULL) / (uint64_t)s_up_total);
        if (pct != last_pct && s_progress != NULL) {
            last_pct = pct;
            if (is_clip) {
                snprintf(msg, sizeof(msg), "LIVE POSTER CLIP  %u%%", pct);
            } else {
                snprintf(msg, sizeof(msg), "GALLERY SLOT #%u  %u%%", (unsigned)(s_up_slot + 1U), pct);
            }
            s_progress(true, pct, msg);
        }

        snprintf(msg, sizeof(msg), "$GAL_ACK,%lu\n", (unsigned long)received);
        reply_str(msg);
    }

    bool flushed = fflush(fp) == 0 && fsync(fileno(fp)) == 0;
    int closed = fclose(fp);
    fp = NULL;
    if (!flushed || closed != 0) {
        reply_str("$GAL_ERR,FLUSH_FAIL\n");
        goto cleanup;
    }

    uint8_t actual_sha[32] = {0};
    size_t hlen = 0;
    if (psa_hash_finish(&hash_op, actual_sha, sizeof(actual_sha), &hlen) != PSA_SUCCESS ||
        hlen != 32 || memcmp(actual_sha, s_up_sha, 32) != 0) {
        reply_str("$GAL_ERR,SHA256_MISMATCH\n");
        goto cleanup;
    }

    if (!commit_slot(s_up_slot, tmp_path, dst_path)) {
        reply_str("$GAL_ERR,RENAME_FAIL\n");
        goto cleanup;
    }

    ok = true;
    rescan_slots();
    portENTER_CRITICAL(&s_lock);
    s_info.last_uploaded = s_up_slot;
    const uint8_t cnt = s_info.slot_count;
    portEXIT_CRITICAL(&s_lock);

    snprintf(msg, sizeof(msg), "$GAL_OK,%u,%u\n", (unsigned)s_up_slot, (unsigned)cnt);
    reply_str(msg);
    if (s_uploaded != NULL) {
        s_uploaded(s_up_slot);
    }

cleanup:
    if (fp != NULL) {
        fclose(fp);
    }
    if (!ok) (void)remove_if_present(tmp_path);
    psa_hash_abort(&hash_op);
    if (s_progress != NULL) {
        s_progress(false, ok ? 100 : 0, NULL);
    }
    s_up_worker = NULL;
    atomic_store(&s_up_active, false);
    vTaskDelete(NULL);
}

bool gallery_upload_begin(uint8_t slot, uint32_t total_size, const char *sha256_hex)
{
    if (!s_info.mounted) {
        reply_str("$GAL_ERR,NO_STORAGE\n");
        return false;
    }
    if (atomic_load(&s_up_active) || s_up_worker != NULL) {
        reply_str("$GAL_ERR,BUSY\n");
        return false;
    }
    const bool is_clip = (slot == GALLERY_CLIP_SLOT);
    const uint32_t max_sz = is_clip ? GAL_MAX_CLIP_BYTES : GAL_MAX_FILE_BYTES;
    if ((!is_clip && slot >= GALLERY_MAX_SLOTS) || total_size < 128 || total_size > max_sz ||
        !parse_sha256_hex(sha256_hex, s_up_sha)) {
        reply_str("$GAL_ERR,BAD_ARGS\n");
        return false;
    }

    s_up_slot = slot;
    s_up_total = total_size;
    s_chunk_need = 0;
    s_chunk_have = 0;
    atomic_store_explicit(&s_chunk_ready, false, memory_order_release);
    atomic_store(&s_up_active, true);

    if (xTaskCreatePinnedToCore(gal_upload_worker, "gal_up", 8192, NULL, 5, &s_up_worker, 1) != pdPASS) {
        atomic_store(&s_up_active, false);
        reply_str("$GAL_ERR,NO_MEM\n");
        return false;
    }
    return true;
}

bool gallery_upload_is_active(void)
{
    return atomic_load(&s_up_active);
}

void gallery_upload_feed_bytes(const uint8_t *data, size_t len)
{
    if (!atomic_load(&s_up_active) || atomic_load_explicit(&s_chunk_ready, memory_order_acquire) || s_chunk_need == 0) {
        return;
    }
    size_t offset = 0;
    while (offset < len && s_chunk_have < s_chunk_need) {
        const size_t space = s_chunk_need - s_chunk_have;
        const size_t take = (len - offset < space) ? (len - offset) : space;
        memcpy(&s_chunk_buf[s_chunk_have], &data[offset], take);
        s_chunk_have += take;
        offset += take;
    }
    if (s_chunk_have >= s_chunk_need) {
        atomic_store_explicit(&s_chunk_ready, true, memory_order_release);
        TaskHandle_t w = s_up_worker;
        if (w != NULL) {
            xTaskNotifyGive(w);
        }
    }
}

// Only LVGL owns the decoded clip cache. USB changes files and publishes
// the new generation; the next LVGL update retires the old cache.
static bool delete_files(uint8_t slot)
{
    char path[40];
    backup_path(slot, path);
    if (!remove_if_present(path)) return false;
    slot_path(slot, path, sizeof(path), false);
    return remove_if_present(path);
}

void gallery_store_delete_slot(uint8_t slot)
{
    if (!s_info.mounted || atomic_load(&s_up_active) ||
        (slot >= GALLERY_MAX_SLOTS && slot != GALLERY_CLIP_SLOT)) {
        reply_str("$GAL_ERR,NOT_READY\n");
        return;
    }
    bool ok = delete_files(slot);
    rescan_slots();
    reply_str(ok ? "$GAL_DELETED\n" : "$GAL_ERR,DELETE\n");
}

void gallery_store_clear_all(void)
{
    if (!s_info.mounted || atomic_load(&s_up_active)) {
        reply_str("$GAL_ERR,NOT_READY\n");
        return;
    }
    bool ok = delete_files(GALLERY_CLIP_SLOT);
    for (uint8_t i = 0; i < GALLERY_MAX_SLOTS; ++i) {
        if (!delete_files(i)) ok = false;
    }
    rescan_slots();
    reply_str(ok ? "$GAL_CLEARED\n" : "$GAL_ERR,CLEAR_PARTIAL\n");
}
