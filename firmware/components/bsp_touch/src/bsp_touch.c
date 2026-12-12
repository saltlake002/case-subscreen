// -*- coding: utf-8 -*-
// FL51277 Sitronix 0x55 TDDI 触摸驱动与 LVGL 9 输入设备绑定
// 遵循硬件硬约束：共享 I2C1（绝不误写同总线 0x34 AXP2101），绝不翻转共用复位脚 GPIO26。

#include "bsp_touch.h"
#include "bsp_pins.h"

#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>

#include "driver/gpio.h"
#include "esp_attr.h"
#include "esp_check.h"
#include "esp_log.h"
#include "esp_lvgl_port.h"
#include "esp_rom_sys.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

static const char *TAG = "bsp_touch";

#define TP_I2C_HZ              100000
#define TP_REG_FW_VERSION      0x0000
#define TP_REG_RESOLUTION      0x0005
#define TP_REG_MAX_TOUCHES     0x0009
#define TP_REG_FW_REVISION     0x000C
#define TP_REG_TOUCH_INFO      0x0010
#define TP_REG_MISC_INFO       0x00F0
#define TP_REG_CHIP_ID         0x00F4

#define TP_MISC_COORD_CHKSUM   0x10
#define TP_STATUS_RESET_REQ    0x80
#define TP_STATUS_WITH_COORD   0x08
#define TP_POINT_BYTES         7
#define TP_MAX_POINTS          10
#define TP_REPORT_MAX          (TP_MAX_POINTS * TP_POINT_BYTES + 5)
#define TP_ERR_RELEASE_MS      300

static i2c_master_bus_handle_t s_bus = NULL;
static i2c_master_dev_handle_t s_dev = NULL;
static TaskHandle_t s_task = NULL;
static lv_indev_t *s_indev = NULL;
static portMUX_TYPE s_lock = portMUX_INITIALIZER_UNLOCKED;

static bool s_pressed = false;
static uint16_t s_x = 0;
static uint16_t s_y = 0;
static uint16_t s_native_x = BSP_LCD_H_RES;
static uint16_t s_native_y = BSP_LCD_V_RES;
static uint8_t s_max_touches = TP_MAX_POINTS;
static bool s_has_chksum = false;
static uint32_t s_err_cnt = 0;
static atomic_bool s_rot180 = false;
static atomic_bool s_locked = false;
static atomic_bool s_sleep_intercept = false;
static bsp_touch_wake_cb_t s_wake_cb = NULL;
static bsp_touch_wake_cb_t s_unlock_cb = NULL;
static bool s_swallow_until_release = false;
static TickType_t s_lock_hold_since = 0;

static esp_err_t tp_reg_read(uint16_t reg, uint8_t *buf, size_t len)
{
    const uint8_t addr[2] = { (uint8_t)(reg >> 8), (uint8_t)reg };
    esp_err_t ret = i2c_master_transmit(s_dev, addr, sizeof(addr), 50);
    if (ret != ESP_OK) {
        return ret;
    }
    esp_rom_delay_us(50); // Sitronix NonStretch 固件要求：写地址 STOP 后间隔 50µs 再独立读
    return i2c_master_receive(s_dev, buf, len, 50);
}

static uint8_t tp_checksum(const uint8_t *data, size_t len)
{
    uint16_t sum = 0x5A;
    for (size_t i = 0; i < len; i++) {
        sum += data[i];
        uint8_t lo = (uint8_t)sum;
        lo = (uint8_t)((lo >> 7) | (lo << 1));
        sum = (uint16_t)((sum & 0xFF00) | lo);
    }
    return (uint8_t)sum;
}

static uint16_t scale_axis(uint16_t raw, uint16_t native, uint16_t target)
{
    uint32_t v = (native == 0 || native == target) ? raw : ((uint32_t)raw * target) / native;
    return (uint16_t)(v < target ? v : target - 1);
}

static void IRAM_ATTR tp_isr(void *arg)
{
    (void)arg;
    BaseType_t woken = pdFALSE;
    if (s_task != NULL) {
        vTaskNotifyGiveFromISR(s_task, &woken);
    }
    if (woken == pdTRUE) {
        portYIELD_FROM_ISR();
    }
}

static void lv_touch_read_cb(lv_indev_t *indev, lv_indev_data_t *data)
{
    (void)indev;
    portENTER_CRITICAL(&s_lock);
    data->state = s_pressed ? LV_INDEV_STATE_PRESSED : LV_INDEV_STATE_RELEASED;
    data->point.x = (int32_t)s_x;
    data->point.y = (int32_t)s_y;
    portEXIT_CRITICAL(&s_lock);
}

static void notify_lvgl_indev(void)
{
    if (s_indev != NULL && lvgl_port_lock(0)) {
        lv_indev_read(s_indev);
        lvgl_port_unlock();
    }
}

static void tp_task(void *arg)
{
    (void)arg;
    uint8_t buf[TP_REPORT_MAX];
    const size_t read_len = (size_t)s_max_touches * TP_POINT_BYTES + 5;
    bool err_pending = false;
    TickType_t err_since = 0;

    while (true) {
        const bool by_int = ulTaskNotifyTake(pdTRUE, pdMS_TO_TICKS(100)) > 0;
        if (err_pending && (TickType_t)(xTaskGetTickCount() - err_since) >= pdMS_TO_TICKS(TP_ERR_RELEASE_MS)) {
            err_pending = false;
            portENTER_CRITICAL(&s_lock);
            s_pressed = false;
            portEXIT_CRITICAL(&s_lock);
            notify_lvgl_indev();
        }
        if (!by_int && gpio_get_level(BSP_PIN_TP_INT) != 0) {
            // 若此前处于按下状态，额外确认一次避免抬手边沿丢失导致触控卡死
            portENTER_CRITICAL(&s_lock);
            const bool still_pressed = s_pressed;
            portEXIT_CRITICAL(&s_lock);
            if (!still_pressed) {
                continue;
            }
        }

        if (tp_reg_read(TP_REG_TOUCH_INFO, buf, read_len) != ESP_OK) {
            if (!err_pending) {
                err_pending = true;
                err_since = xTaskGetTickCount();
            }
            continue;
        }
        if (s_has_chksum) {
            const size_t chk_len = (buf[0] & TP_STATUS_WITH_COORD) ? (read_len - 1) : 4;
            if (tp_checksum(buf, chk_len) != buf[read_len - 1]) {
                if (!err_pending) {
                    err_pending = true;
                    err_since = xTaskGetTickCount();
                }
                continue;
            }
        }
        err_pending = false;

        const bool reset_req = (buf[0] & TP_STATUS_RESET_REQ) != 0;
        if (reset_req && ++s_err_cnt <= 5) {
            ESP_LOGW(TAG, "触摸请求复位（0x%02X），与 LCD 共用复位脚暂不处理", buf[0]);
        }

        bool pressed = false;
        uint16_t rx = 0, ry = 0;
        for (int i = 0; !reset_req && i < s_max_touches; i++) {
            const uint8_t *p = &buf[4 + i * TP_POINT_BYTES];
            if (p[0] & 0x80) {
                rx = (uint16_t)(((p[0] & 0x3F) << 8) | p[1]);
                ry = (uint16_t)(((p[2] & 0x3F) << 8) | p[3]);
                pressed = true;
                break;
            }
        }

        // 睡眠拦截：手指轻点仅唤醒屏幕，吞掉本次按压直到抬手，避免误触底层按钮
        if (atomic_load(&s_sleep_intercept)) {
            if (pressed && !s_swallow_until_release) {
                s_swallow_until_release = true;
                bsp_touch_wake_cb_t cb = s_wake_cb;
                if (cb != NULL) {
                    cb();
                }
            }
            pressed = false;
        } else if (s_swallow_until_release) {
            if (!pressed) {
                s_swallow_until_release = false;
            }
            pressed = false;
        }

        // 触控防误触锁开启时，忽略常规触摸；任意位置持续长按 2.0 秒自动解锁防锁死
        if (atomic_load(&s_locked)) {
            if (pressed) {
                const TickType_t now_tk = xTaskGetTickCount();
                if (s_lock_hold_since == 0) {
                    s_lock_hold_since = now_tk;
                } else if ((TickType_t)(now_tk - s_lock_hold_since) >= pdMS_TO_TICKS(2000)) {
                    s_lock_hold_since = 0;
                    s_swallow_until_release = true;
                    atomic_store(&s_locked, false);
                    bsp_touch_wake_cb_t ucb = s_unlock_cb;
                    if (ucb != NULL) {
                        ucb();
                    }
                }
            } else {
                s_lock_hold_since = 0;
            }
            pressed = false;
        } else {
            s_lock_hold_since = 0;
        }

        portENTER_CRITICAL(&s_lock);
        s_pressed = pressed;
        if (pressed) {
            uint16_t sx = scale_axis(rx, s_native_x, BSP_LCD_H_RES);
            uint16_t sy = scale_axis(ry, s_native_y, BSP_LCD_V_RES);
            if (atomic_load(&s_rot180)) {
                sx = (uint16_t)((BSP_LCD_H_RES - 1U) - sx);
                sy = (uint16_t)((BSP_LCD_V_RES - 1U) - sy);
            }
            s_x = sx;
            s_y = sy;
        }
        portEXIT_CRITICAL(&s_lock);
        notify_lvgl_indev();
    }
}

esp_err_t bsp_touch_get_i2c_bus(i2c_master_bus_handle_t *out_bus)
{
    ESP_RETURN_ON_FALSE(out_bus != NULL, ESP_ERR_INVALID_ARG, TAG, "out_bus 为空");
    if (s_bus == NULL) {
        const i2c_master_bus_config_t cfg = {
            .i2c_port = BSP_I2C1_PORT,
            .sda_io_num = BSP_PIN_I2C1_SDA,
            .scl_io_num = BSP_PIN_I2C1_SCL,
            .clk_source = I2C_CLK_SRC_DEFAULT,
            .glitch_ignore_cnt = 7,
            .flags.enable_internal_pullup = true,
        };
        ESP_RETURN_ON_ERROR(i2c_new_master_bus(&cfg, &s_bus), TAG, "创建共享 I2C1 失败");
    }
    *out_bus = s_bus;
    return ESP_OK;
}

esp_err_t bsp_touch_init(lv_display_t *disp)
{
    ESP_RETURN_ON_FALSE(disp != NULL, ESP_ERR_INVALID_ARG, TAG, "disp 为空");

    i2c_master_bus_handle_t bus = NULL;
    ESP_RETURN_ON_ERROR(bsp_touch_get_i2c_bus(&bus), TAG, "获取 I2C1 失败");

    if (i2c_master_probe(bus, BSP_I2C_ADDR_FL51277_TP, 100) != ESP_OK) {
        ESP_LOGW(TAG, "触摸 0x%02X 无应答，跳过触摸初始化（不影响显示）", BSP_I2C_ADDR_FL51277_TP);
        return ESP_ERR_NOT_FOUND;
    }

    const i2c_device_config_t dcfg = {
        .dev_addr_length = I2C_ADDR_BIT_LEN_7,
        .device_address = BSP_I2C_ADDR_FL51277_TP,
        .scl_speed_hz = TP_I2C_HZ,
    };
    ESP_RETURN_ON_ERROR(i2c_master_bus_add_device(bus, &dcfg, &s_dev), TAG, "挂载触摸设备失败");

    uint8_t ver[2] = {0}, rev[4] = {0}, res[4] = {0}, max_tp = 0, chip_id = 0, misc = 0;
    ESP_RETURN_ON_ERROR(tp_reg_read(TP_REG_FW_VERSION, ver, sizeof(ver)), TAG, "读版本失败");
    ESP_RETURN_ON_ERROR(tp_reg_read(TP_REG_FW_REVISION, rev, sizeof(rev)), TAG, "读修订失败");
    ESP_RETURN_ON_ERROR(tp_reg_read(TP_REG_RESOLUTION, res, sizeof(res)), TAG, "读分辨率失败");
    ESP_RETURN_ON_ERROR(tp_reg_read(TP_REG_MAX_TOUCHES, &max_tp, 1), TAG, "读触点数失败");
    ESP_RETURN_ON_ERROR(tp_reg_read(TP_REG_CHIP_ID, &chip_id, 1), TAG, "读芯片 ID 失败");
    ESP_RETURN_ON_ERROR(tp_reg_read(TP_REG_MISC_INFO, &misc, 1), TAG, "读 Misc 失败");

    const uint16_t nx = (uint16_t)(((res[0] & 0x3F) << 8) | res[1]);
    const uint16_t ny = (uint16_t)(((res[2] & 0x3F) << 8) | res[3]);
    if (nx > 0 && ny > 0) {
        s_native_x = nx;
        s_native_y = ny;
    }
    if (max_tp >= 1 && max_tp <= TP_MAX_POINTS) {
        s_max_touches = max_tp;
    }
    s_has_chksum = (misc & TP_MISC_COORD_CHKSUM) != 0;

    // 先创建 LVGL 输入设备，再启动中断与触摸任务，消除启动竞态
    if (lvgl_port_lock(0)) {
        s_indev = lv_indev_create();
        lv_indev_set_type(s_indev, LV_INDEV_TYPE_POINTER);
        lv_indev_set_mode(s_indev, LV_INDEV_MODE_EVENT);
        lv_indev_set_read_cb(s_indev, lv_touch_read_cb);
        lv_indev_set_display(s_indev, disp);
        lvgl_port_unlock();
    }
    ESP_RETURN_ON_FALSE(s_indev != NULL, ESP_ERR_NO_MEM, TAG, "创建 LVGL 触摸输入设备失败");

    if (xTaskCreate(tp_task, "bsp_touch", 4096, NULL, 5, &s_task) != pdPASS) {
        return ESP_ERR_NO_MEM;
    }

    const gpio_config_t icfg = {
        .pin_bit_mask = 1ULL << BSP_PIN_TP_INT,
        .mode = GPIO_MODE_INPUT,
        .pull_up_en = GPIO_PULLUP_ENABLE,
        .pull_down_en = GPIO_PULLDOWN_DISABLE,
        .intr_type = GPIO_INTR_NEGEDGE,
    };
    ESP_RETURN_ON_ERROR(gpio_config(&icfg), TAG, "配置触摸中断脚失败");
    gpio_install_isr_service(0);
    ESP_RETURN_ON_ERROR(gpio_isr_handler_add(BSP_PIN_TP_INT, tp_isr, NULL), TAG, "注册触摸中断失败");

    ESP_LOGI(TAG, "FL51277 触摸已绑定 LVGL：FW=0x%02X.%02X ChipID=0x%02X %ux%u (%u点)",
             ver[0], ver[1], chip_id, s_native_x, s_native_y, s_max_touches);
    return ESP_OK;
}

void bsp_touch_set_rotation_180(bool rot180)
{
    atomic_store(&s_rot180, rot180);
}

void bsp_touch_set_locked(bool locked)
{
    atomic_store(&s_locked, locked);
    if (locked) {
        s_swallow_until_release = true;
    }
}

bool bsp_touch_is_locked(void)
{
    return atomic_load(&s_locked);
}

void bsp_touch_set_sleep_intercept(bool sleeping, bsp_touch_wake_cb_t on_wake)
{
    s_wake_cb = on_wake;
    atomic_store(&s_sleep_intercept, sleeping);
}

void bsp_touch_set_unlock_cb(bsp_touch_wake_cb_t on_unlock)
{
    s_unlock_cb = on_unlock;
}
