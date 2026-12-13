// -*- coding: utf-8 -*-
// 机箱副屏 Monolith OS v4.0（ESP32-P4X rev3 + FL51277 440x1920 60Hz + 5 模态 Dock + 声学频谱 Hi-Fi 中控 + 免拔线 USB OTA）

#include "bsp_display.h"
#include "bsp_touch.h"
#include "comm/protocol.h"
#include "comm/usb_link.h"
#include "comm/usb_ota.h"
#include "core/ai_store.h"
#include "core/audio_store.h"
#include "core/brightness_ctrl.h"
#include "core/gallery_store.h"
#include "core/pad_store.h"
#include "core/telemetry_store.h"
#include "esp_log.h"
#include "nvs_flash.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "ui/ui_manager.h"

static const char *TAG = "subscreen_app";

static void init_nvs(void)
{
    esp_err_t ret = nvs_flash_init();
    if (ret == ESP_ERR_NVS_NO_FREE_PAGES || ret == ESP_ERR_NVS_NEW_VERSION_FOUND) {
        ESP_ERROR_CHECK(nvs_flash_erase());
        ret = nvs_flash_init();
    }
    ESP_ERROR_CHECK(ret);
}

static void on_ota_begin_req(uint32_t total_size, const char *sha256_hex)
{
    (void)usb_ota_begin(total_size, sha256_hex);
}

static void on_ota_pre_reboot(void)
{
    // 先灭屏关背光降低 5V 电源轨负载，再主动断开 TinyUSB 供主机干净重枚举，避免热重启瞬间触发掉电回滚
    (void)bsp_display_set_sleep(true);
    usb_link_prepare_reboot();
}

static void on_gal_put_req(uint8_t slot, uint32_t total_size, const char *sha256_hex)
{
    (void)gallery_upload_begin(slot, total_size, sha256_hex);
}

void app_main(void)
{
    ESP_LOGI(TAG, "启动机箱副屏 Monolith OS v4.0（5 模态 Dock · 60Hz 声学频谱 · 纯黑/白双主题 · USB OTA [%s]）",
             usb_ota_running_partition_label());

    // 1. 初始化 NVS 并读取上次保存的亮度与 180° 倒装方向
    init_nvs();
    const uint8_t init_bl = brightness_ctrl_load_initial();
    const bool init_rot180 = ui_manager_load_saved_rot180();

    // 2. 初始化核心监控、声学、宏键盘与 7MB 画廊数据仓库
    telemetry_store_init();
    audio_store_init();
    pad_store_init();
    ai_store_init();
    if (gallery_store_init() != ESP_OK) {
        ESP_LOGW(TAG, "7MB 画廊存储挂载异常，仍可使用瑞士翻页钟");
    }

    // 3. 初始化 440x1920 60Hz FL51277 显示 + PPA 防撕裂双缓冲
    lv_display_t *disp = NULL;
    if (bsp_display_init(init_bl, init_rot180, &disp) != ESP_OK) {
        ESP_LOGE(TAG, "屏幕初始化失败，停止启动");
        usb_ota_finish_boot(false);
        return;
    }

    // 4. 绑定 Sitronix 0x55 触摸到 LVGL（同步 180° 镜像）
    bsp_touch_set_rotation_180(init_rot180);
    if (bsp_touch_init(disp) != ESP_OK) {
        ESP_LOGW(TAG, "触摸初始化未就绪，仅运行显示与监控模式");
    }

    // 5. 构建 Monolith OS v4.0 5 模态 LVGL 界面
    if (ui_manager_init(disp) != ESP_OK) {
        usb_ota_finish_boot(false);
        return;
    }

    // 6. 初始化免拔线 USB 高速 OTA 引擎、画廊上传引擎、音频封面位图通道与双向协议回调
    usb_ota_init(usb_link_send, ui_manager_set_ota_progress);
    usb_ota_set_pre_reboot_cb(on_ota_pre_reboot);
    gallery_upload_init(usb_link_send, ui_manager_set_ota_progress, ui_manager_notify_poster_uploaded);
    audio_store_set_reply_cb(usb_link_send);

    const protocol_callbacks_t proto_cbs = {
        .on_reply = usb_link_send,
        .on_page_req = ui_manager_request_face,
        .on_mode_req = ui_manager_request_mode,
        .on_brightness_req = ui_manager_request_brightness,
        .on_dim_req = ui_manager_request_dim,
        .on_theme_req = ui_manager_notify_theme_changed,
        .on_sleep_req = ui_manager_request_sleep,
        .on_rot180_req = ui_manager_request_rot180,
        .on_light_req = ui_manager_request_light_theme,
        .on_lock_req = ui_manager_request_touch_lock,
        .on_ota_begin = on_ota_begin_req,
        .on_gal_put = on_gal_put_req,
        .on_live_rx = ui_manager_notify_live_rx,
    };
    protocol_init(&proto_cbs);

    // Check local readiness only. A disconnected PC is a valid boot.
    const bool usb_ok = usb_link_init() == ESP_OK;
    bool healthy = usb_ok;
    if (usb_ok) {
        healthy = false;
        for (int i = 0; i < 150; ++i) {
            if (ui_manager_tick_seen() && bsp_display_frame_submitted()) {
                healthy = true;
                break;
            }
            vTaskDelay(pdMS_TO_TICKS(20));
        }
    }
    if (!usb_ota_finish_boot(healthy)) {
        ESP_LOGE(TAG, "启动自检失败，未确认 OTA 镜像");
        return;
    }

    ESP_LOGI(TAG, "Monolith OS v4.0 就绪：440x1920 @ 60Hz, 方向=%s, CIE背光=%u%%, 分区=%s",
             init_rot180 ? "180°" : "0°", init_bl, usb_ota_running_partition_label());
}
