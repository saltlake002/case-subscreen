// -*- coding: utf-8 -*-
#include "usb_link.h"
#include "protocol.h"
#include "usb_ota.h"
#include "core/audio_store.h"
#include "core/gallery_store.h"

#include "esp_check.h"
#include "esp_log.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "tinyusb.h"
#include "tinyusb_default_config.h"
#include "tinyusb_cdc_acm.h"
#include "tusb.h"

static const char *TAG = "usb_link";
static uint8_t s_rx_buf[1024];

static void cdc_rx_callback(int itf, cdcacm_event_t *event)
{
    (void)event;
    size_t rx_size = 0;
    while (tinyusb_cdcacm_read((tinyusb_cdcacm_itf_t)itf, s_rx_buf, sizeof(s_rx_buf), &rx_size) == ESP_OK &&
           rx_size > 0) {
        if (usb_ota_is_active()) {
            usb_ota_feed_bytes(s_rx_buf, rx_size);
        } else if (gallery_upload_is_active()) {
            gallery_upload_feed_bytes(s_rx_buf, rx_size);
        } else if (audio_store_rx_is_active()) {
            audio_store_rx_feed_bytes(s_rx_buf, rx_size);
        } else {
            protocol_feed_bytes(s_rx_buf, rx_size);
        }
    }
}

void usb_link_send(const char *data, size_t len)
{
    if (data == NULL || len == 0) {
        return;
    }
    tinyusb_cdcacm_write_queue(TINYUSB_CDC_ACM_0, (const uint8_t *)data, len);
    tinyusb_cdcacm_write_flush(TINYUSB_CDC_ACM_0, 0);
}

void usb_link_prepare_reboot(void)
{
    (void)tinyusb_cdcacm_write_flush(TINYUSB_CDC_ACM_0, pdMS_TO_TICKS(150));
    vTaskDelay(pdMS_TO_TICKS(60));
    (void)tud_disconnect();
}

esp_err_t usb_link_init(void)
{
    const tinyusb_config_t tusb_cfg = TINYUSB_DEFAULT_CONFIG();
    ESP_RETURN_ON_ERROR(tinyusb_driver_install(&tusb_cfg), TAG, "安装 TinyUSB 驱动失败");

    const tinyusb_config_cdcacm_t acm_cfg = {
        .cdc_port = TINYUSB_CDC_ACM_0,
        .callback_rx = &cdc_rx_callback,
        .callback_rx_wanted_char = NULL,
        .callback_line_state_changed = NULL,
        .callback_line_coding_changed = NULL,
    };
    ESP_RETURN_ON_ERROR(tinyusb_cdcacm_init(&acm_cfg), TAG, "初始化 TinyUSB CDC ACM 失败");

    ESP_LOGI(TAG, "USB 监控数据通道已就绪（请将电脑连接至丝印 \"USB\" Type-C 口，免驱 CDC 串口）");
    return ESP_OK;
}
