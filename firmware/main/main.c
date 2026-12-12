// -*- coding: utf-8 -*-
// 机箱副屏 Monolith Suite v3.0（ESP32-P4X rev3 + FL51277 440x1920 60Hz + PPA 180° + CIE 渐变背光 + 免拔线 USB OTA）

#include "bsp_display.h"
#include "bsp_touch.h"
#include "comm/protocol.h"
#include "comm/usb_link.h"
#include "comm/usb_ota.h"
#include "core/brightness_ctrl.h"
#include "core/telemetry_store.h"
#include "esp_log.h"
#include "nvs_flash.h"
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

void app_main(void)
{
    ESP_LOGI(TAG, "启动机箱副屏 Monolith Suite v3.0（无顶栏 60Hz · CIE 渐变 · PPA 180° · 免拔线 USB OTA [%s]）",
             usb_ota_running_partition_label());

    // 1. 初始化 NVS 并读取上次保存的亮度与 180° 倒装方向
    init_nvs();
    const uint8_t init_bl = brightness_ctrl_load_initial();
    const bool init_rot180 = ui_manager_load_saved_rot180();

    // 2. 初始化核心监控数据仓库（默认平滑离线 DEMO，收到 USB 真包自动切 LIVE）
    telemetry_store_init();

    // 3. 初始化 440x1920 60Hz FL51277 显示 + PPA 防撕裂双缓冲（支持硬件 180° 与 CIE 渐变）
    lv_display_t *disp = NULL;
    if (bsp_display_init(init_bl, init_rot180, &disp) != ESP_OK) {
        ESP_LOGE(TAG, "屏幕初始化失败，停止启动");
        return;
    }

    // 4. 绑定 Sitronix 0x55 触摸到 LVGL（同步 180° 镜像，绝不触碰共用复位脚 GPIO26）
    bsp_touch_set_rotation_180(init_rot180);
    if (bsp_touch_init(disp) != ESP_OK) {
        ESP_LOGW(TAG, "触摸初始化未就绪，仅运行显示与监控模式");
    }

    // 5. 构建 Monolith v3.0 无顶栏 60Hz 5 页 LVGL 监控界面
    ESP_ERROR_CHECK(ui_manager_init(disp));

    // 6. 初始化免拔线 USB 高速 OTA 引擎与监控协议回调
    usb_ota_init(usb_link_send, ui_manager_set_ota_progress);

    const protocol_callbacks_t proto_cbs = {
        .on_reply = usb_link_send,
        .on_page_req = ui_manager_request_page,
        .on_brightness_req = ui_manager_request_brightness,
        .on_theme_req = ui_manager_notify_theme_changed,
        .on_sleep_req = ui_manager_request_sleep,
        .on_rot180_req = ui_manager_request_rot180,
        .on_light_req = ui_manager_request_light_theme,
        .on_ota_begin = on_ota_begin_req,
        .on_live_rx = ui_manager_notify_live_rx,
    };
    protocol_init(&proto_cbs);

    if (usb_link_init() != ESP_OK) {
        ESP_LOGW(TAG, "USB CDC 通道启动失败，保持离线演示模式");
    }

    // 7. 所有核心硬件子系统自检通过：确认当前 OTA 槽位有效，取消自动回滚
    usb_ota_confirm_running_app();

    ESP_LOGI(TAG, "Monolith v3.0 就绪：440x1920 @ 60Hz, 方向=%s, CIE背光=%u%%, 分区=%s",
             init_rot180 ? "180°" : "0°", init_bl, usb_ota_running_partition_label());
}
