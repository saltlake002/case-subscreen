// -*- coding: utf-8 -*-
// 免拔线 USB 2.0 高速 CDC 分区 OTA 引擎（4KB 流控分块 + 硬件 SHA-256 校验 + 失败自动回滚）

#include "usb_ota.h"

#include <ctype.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>

#include "esp_log.h"
#include "esp_ota_ops.h"
#include "esp_system.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "psa/crypto.h"

static const char *TAG = "usb_ota";

#define OTA_CHUNK_BYTES   4096U
#define OTA_TIMEOUT_MS    12000U

static usb_ota_reply_fn_t s_reply = NULL;
static usb_ota_progress_fn_t s_progress = NULL;
static usb_ota_pre_reboot_fn_t s_pre_reboot = NULL;

static atomic_bool s_active = false;
static TaskHandle_t s_worker = NULL;

static uint8_t s_chunk_buf[OTA_CHUNK_BYTES];
static volatile size_t s_chunk_need = 0;
static volatile size_t s_chunk_have = 0;
static atomic_bool s_chunk_ready = false;

static uint32_t s_total_size = 0;
static uint8_t s_expected_sha[32];
static const esp_partition_t *s_target_part = NULL;

static void reply_str(const char *msg)
{
    if (s_reply != NULL && msg != NULL) {
        s_reply(msg, strlen(msg));
    }
}

static bool parse_sha256_hex(const char *hex, uint8_t out[32])
{
    if (hex == NULL || strlen(hex) != 64) {
        return false;
    }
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

static void notify_progress(bool active, uint8_t pct, const char *text)
{
    if (s_progress != NULL) {
        s_progress(active, pct, text);
    }
}

static void ota_worker_task(void *arg)
{
    (void)arg;
    esp_ota_handle_t ota_h = 0;
    psa_hash_operation_t hash_op = PSA_HASH_OPERATION_INIT;

    char msg[96];
    uint32_t received = 0;
    bool ok = false;

    esp_err_t err = esp_ota_begin(s_target_part, OTA_WITH_SEQUENTIAL_WRITES, &ota_h);
    if (err != ESP_OK) {
        ESP_LOGE(TAG, "esp_ota_begin 失败: %s", esp_err_to_name(err));
        snprintf(msg, sizeof(msg), "$OTA_ERR,BEGIN_%s\n", esp_err_to_name(err));
        reply_str(msg);
        goto cleanup;
    }

    if (psa_hash_setup(&hash_op, PSA_ALG_SHA_256) != PSA_SUCCESS) {
        ESP_LOGE(TAG, "psa_hash_setup 失败");
        reply_str("$OTA_ERR,SHA_INIT\n");
        goto abort_ota;
    }

    // 准备首块并通知主机开始发送
    s_chunk_have = 0;
    s_chunk_need = (s_total_size < OTA_CHUNK_BYTES) ? s_total_size : OTA_CHUNK_BYTES;
    atomic_store_explicit(&s_chunk_ready, false, memory_order_release);

    notify_progress(true, 0, "USB OTA READY");
    snprintf(msg, sizeof(msg), "$OTA_READY,%u,%s\n", (unsigned)OTA_CHUNK_BYTES, s_target_part->label);
    reply_str(msg);

    uint8_t last_pct = 255;
    while (received < s_total_size) {
        if (ulTaskNotifyTake(pdTRUE, pdMS_TO_TICKS(OTA_TIMEOUT_MS)) == 0) {
            ESP_LOGE(TAG, "USB OTA 接收超时（已收 %lu/%lu）", (unsigned long)received, (unsigned long)s_total_size);
            reply_str("$OTA_ERR,TIMEOUT\n");
            goto abort_ota;
        }
        if (!atomic_load_explicit(&s_chunk_ready, memory_order_acquire)) {
            continue;
        }

        const size_t n = s_chunk_need;
        err = esp_ota_write(ota_h, s_chunk_buf, n);
        if (err != ESP_OK) {
            ESP_LOGE(TAG, "esp_ota_write 失败: %s", esp_err_to_name(err));
            snprintf(msg, sizeof(msg), "$OTA_ERR,WRITE_%s\n", esp_err_to_name(err));
            reply_str(msg);
            goto abort_ota;
        }

        (void)psa_hash_update(&hash_op, s_chunk_buf, n);
        received += (uint32_t)n;

        // 先重置下一块接收状态，再向主机发送 ACK 放行下一块
        const uint32_t rem = s_total_size - received;
        s_chunk_have = 0;
        s_chunk_need = (rem < OTA_CHUNK_BYTES) ? rem : OTA_CHUNK_BYTES;
        atomic_store_explicit(&s_chunk_ready, false, memory_order_release);

        const uint8_t pct = (uint8_t)(((uint64_t)received * 100ULL) / (uint64_t)s_total_size);
        if (pct != last_pct) {
            last_pct = pct;
            snprintf(msg, sizeof(msg), "FLASHING %s  %u%%", s_target_part->label, pct);
            notify_progress(true, pct, msg);
        }

        snprintf(msg, sizeof(msg), "$OTA_ACK,%lu\n", (unsigned long)received);
        reply_str(msg);
    }

    // 校验完整镜像 SHA-256
    notify_progress(true, 100, "VERIFYING SHA-256...");
    uint8_t actual_sha[32] = {0};
    size_t hash_len = 0;
    if (psa_hash_finish(&hash_op, actual_sha, sizeof(actual_sha), &hash_len) != PSA_SUCCESS ||
        hash_len != 32 ||
        memcmp(actual_sha, s_expected_sha, 32) != 0) {
        ESP_LOGE(TAG, "USB OTA SHA-256 校验不匹配！");
        reply_str("$OTA_ERR,SHA256_MISMATCH\n");
        goto abort_ota;
    }

    err = esp_ota_end(ota_h);
    ota_h = 0;
    if (err != ESP_OK) {
        ESP_LOGE(TAG, "esp_ota_end 失败: %s", esp_err_to_name(err));
        snprintf(msg, sizeof(msg), "$OTA_ERR,END_%s\n", esp_err_to_name(err));
        reply_str(msg);
        goto cleanup;
    }

    err = esp_ota_set_boot_partition(s_target_part);
    if (err != ESP_OK) {
        ESP_LOGE(TAG, "esp_ota_set_boot_partition 失败: %s", esp_err_to_name(err));
        snprintf(msg, sizeof(msg), "$OTA_ERR,SETBOOT_%s\n", esp_err_to_name(err));
        reply_str(msg);
        goto cleanup;
    }

    ok = true;
    notify_progress(true, 100, "VERIFIED • REBOOTING");
    ESP_LOGI(TAG, "USB OTA 校验通过，切换到分区 %s，正在优雅卸载并重启...", s_target_part->label);
    snprintf(msg, sizeof(msg), "$OTA_OK,%s\n", s_target_part->label);
    reply_str(msg);
    vTaskDelay(pdMS_TO_TICKS(220));
    if (s_pre_reboot != NULL) {
        s_pre_reboot();
    }
    vTaskDelay(pdMS_TO_TICKS(150));
    esp_restart();

abort_ota:
    if (ota_h != 0) {
        esp_ota_abort(ota_h);
    }
cleanup:
    psa_hash_abort(&hash_op);
    if (!ok) {
        atomic_store(&s_active, false);
        notify_progress(false, 0, NULL);
    }
    s_worker = NULL;
    vTaskDelete(NULL);
}

void usb_ota_init(usb_ota_reply_fn_t reply_fn, usb_ota_progress_fn_t progress_fn)
{
    s_reply = reply_fn;
    s_progress = progress_fn;
}

void usb_ota_set_pre_reboot_cb(usb_ota_pre_reboot_fn_t fn)
{
    s_pre_reboot = fn;
}

bool usb_ota_begin(uint32_t total_size, const char *expected_sha256_hex)
{
    if (atomic_load(&s_active) || s_worker != NULL) {
        reply_str("$OTA_ERR,BUSY\n");
        return false;
    }
    if (total_size == 0 || !parse_sha256_hex(expected_sha256_hex, s_expected_sha)) {
        reply_str("$OTA_ERR,BAD_ARGS\n");
        return false;
    }
    const esp_partition_t *next = esp_ota_get_next_update_partition(NULL);
    if (next == NULL) {
        reply_str("$OTA_ERR,NO_OTA_PART\n");
        return false;
    }
    if (total_size > next->size) {
        reply_str("$OTA_ERR,TOO_LARGE\n");
        return false;
    }

    s_target_part = next;
    s_total_size = total_size;
    s_chunk_need = 0;
    s_chunk_have = 0;
    atomic_store_explicit(&s_chunk_ready, false, memory_order_release);
    atomic_store(&s_active, true);

    if (xTaskCreatePinnedToCore(ota_worker_task, "usb_ota", 8192, NULL, 6, &s_worker, 1) != pdPASS) {
        atomic_store(&s_active, false);
        reply_str("$OTA_ERR,NO_MEM\n");
        return false;
    }
    return true;
}

bool usb_ota_is_active(void)
{
    return atomic_load(&s_active);
}

void usb_ota_feed_bytes(const uint8_t *data, size_t len)
{
    if (!atomic_load(&s_active) || atomic_load_explicit(&s_chunk_ready, memory_order_acquire) || s_chunk_need == 0) {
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
        TaskHandle_t w = s_worker;
        if (w != NULL) {
            xTaskNotifyGive(w);
        }
    }
}

static atomic_bool s_boot_ready;
bool usb_ota_boot_ready(void) { return atomic_load(&s_boot_ready); }

bool usb_ota_finish_boot(bool healthy)
{
    const esp_partition_t *running = esp_ota_get_running_partition();
    esp_ota_img_states_t state = ESP_OTA_IMG_UNDEFINED;
    if (running == NULL) return false;
    esp_err_t status = esp_ota_get_state_partition(running, &state);
    // A fresh full flash can have an empty otadata partition.
    if (status != ESP_OK && status != ESP_ERR_NOT_FOUND) {
        ESP_LOGE(TAG, "读取启动槽位状态失败: %s", esp_err_to_name(status));
        return false;
    }
    if (state == ESP_OTA_IMG_PENDING_VERIFY) {
        if (!healthy || esp_ota_mark_app_valid_cancel_rollback() != ESP_OK) {
            ESP_LOGE(TAG, "OTA 自检或确认失败，尝试回滚");
            if (esp_ota_check_rollback_is_possible()) {
                esp_err_t err = esp_ota_mark_app_invalid_rollback_and_reboot();
                ESP_LOGE(TAG, "回滚失败: %s", esp_err_to_name(err));
            } else {
                ESP_LOGE(TAG, "没有可回滚镜像，请使用 UART 恢复");
            }
            return false;
        }
    }
    atomic_store(&s_boot_ready, healthy);
    return healthy;
}

const char *usb_ota_running_partition_label(void)
{
    const esp_partition_t *running = esp_ota_get_running_partition();
    return (running != NULL) ? running->label : "unknown";
}
