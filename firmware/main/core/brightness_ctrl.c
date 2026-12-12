// -*- coding: utf-8 -*-
#include "brightness_ctrl.h"
#include "bsp_display.h"

#include "esp_log.h"
#include "esp_timer.h"
#include "nvs.h"

static const char *TAG = "brightness";

#define NVS_NAMESPACE      "subscreen"
#define NVS_KEY_BRIGHTNESS "bl_pct"
#define DEFAULT_BRIGHTNESS 45U
#define SAVE_DEBOUNCE_US   1500000LL

static uint8_t s_current = DEFAULT_BRIGHTNESS;
static bool s_dirty = false;
static int64_t s_dirty_since_us = 0;

uint8_t brightness_ctrl_load_initial(void)
{
    nvs_handle_t h = 0;
    uint8_t val = DEFAULT_BRIGHTNESS;
    if (nvs_open(NVS_NAMESPACE, NVS_READONLY, &h) == ESP_OK) {
        if (nvs_get_u8(h, NVS_KEY_BRIGHTNESS, &val) != ESP_OK || val < 5 || val > 100) {
            val = DEFAULT_BRIGHTNESS;
        }
        nvs_close(h);
    }
    s_current = val;
    return val;
}

esp_err_t brightness_ctrl_set(uint8_t percent)
{
    if (percent > 100) {
        percent = 100;
    }
    s_current = percent;
    s_dirty = true;
    s_dirty_since_us = esp_timer_get_time();
    return bsp_display_set_brightness(percent);
}

esp_err_t brightness_ctrl_set_immediate(uint8_t percent)
{
    if (percent > 100) {
        percent = 100;
    }
    s_current = percent;
    s_dirty = true;
    s_dirty_since_us = esp_timer_get_time();
    return bsp_display_fade_brightness(percent, 0);
}

uint8_t brightness_ctrl_get(void)
{
    return s_current;
}

void brightness_ctrl_flush_if_dirty(void)
{
    if (!s_dirty) {
        return;
    }
    if (esp_timer_get_time() - s_dirty_since_us < SAVE_DEBOUNCE_US) {
        return;
    }
    s_dirty = false;

    // 息屏（0%）不覆盖持久化亮度，防止下次上电全黑误以为故障
    if (s_current < 5) {
        return;
    }
    nvs_handle_t h = 0;
    if (nvs_open(NVS_NAMESPACE, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_u8(h, NVS_KEY_BRIGHTNESS, s_current);
        nvs_commit(h);
        nvs_close(h);
        ESP_LOGI(TAG, "背光亮度 %u%% 已保存到 NVS", s_current);
    }
}
