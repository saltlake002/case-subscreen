// -*- coding: utf-8 -*-
// 机箱副屏一期固件：440x1920 60Hz 极简硬件性能监控（ESP32-P4X + FL51277 + LVGL 9 + TinyUSB CDC）

#include "bsp_display.h"
#include "bsp_touch.h"
#include "comm/protocol.h"
#include "comm/usb_link.h"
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

void app_main(void)
{
    ESP_LOGI(TAG, "启动机箱副屏 Monolith Suite v2.0（4 套无卡片表盘 + 控制台）");

    // 1. 初始化 NVS 并读取上次保存的亮度（默认 45% 柔和起步）
    init_nvs();
    const uint8_t init_bl = brightness_ctrl_load_initial();

    // 2. 初始化核心监控数据仓库（默认进入平滑离线 DEMO，收到 USB 真包自动切 LIVE）
    telemetry_store_init();

    // 3. 初始化 440x1920 60Hz FL51277 显示 + PPA 防撕裂 LVGL 9
    lv_display_t *disp = NULL;
    if (bsp_display_init(init_bl, &disp) != ESP_OK) {
        ESP_LOGE(TAG, "屏幕初始化失败，停止启动");
        return;
    }

    // 4. 绑定 Sitronix 0x55 触摸到 LVGL（共享 I2C1，绝不触碰共用复位脚 GPIO26）
    if (bsp_touch_init(disp) != ESP_OK) {
        ESP_LOGW(TAG, "触摸初始化未就绪，仅运行显示与监控模式");
    }

    // 5. 构建 Monolith 5 页 LVGL 监控界面（01 SWISS / 02 BRAUN / 03 MATRIX / 04 HUD / 05 CTL）
    ESP_ERROR_CHECK(ui_manager_init(disp));

    // 6. 注册监控协议回调并启动 USB 2.0 OTG CDC 虚拟串口（丝印 "USB" 口）
    const protocol_callbacks_t proto_cbs = {
        .on_reply = usb_link_send,
        .on_page_req = ui_manager_request_page,
        .on_brightness_req = ui_manager_request_brightness,
        .on_theme_req = ui_manager_notify_theme_changed,
    };
    protocol_init(&proto_cbs);

    if (usb_link_init() != ESP_OK) {
        ESP_LOGW(TAG, "USB CDC 通道启动失败，保持离线演示模式");
    }

    ESP_LOGI(TAG, "机箱副屏就绪：440x1920 @ 60Hz，初始亮度=%u%%，等待电脑端 USB 监控数据", init_bl);
}
