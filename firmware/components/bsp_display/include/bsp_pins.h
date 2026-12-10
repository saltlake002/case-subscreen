// -*- coding: utf-8 -*-
// ESP32-P4X AIBox R3 板级引脚定义（依据 SCH_P4X_2026-10-13 原理图与硬件开发手册 V1.0）
#pragma once

#include "driver/gpio.h"
#include "driver/i2c_types.h"

// 显示与触摸（30-pin MIPI-DSI 座 FPC1）
#define BSP_PIN_LCD_RST         GPIO_NUM_26   // LCD_RST 与 TP_RST 共用！LCD 复位后触摸严禁再拉低
#define BSP_PIN_LCD_BL          GPIO_NUM_30   // SY7200 EN/PWM（20kHz~1MHz 调光，高有效）
#define BSP_PIN_TP_INT          GPIO_NUM_27   // 触摸中断（下降沿有效）
#define BSP_PIN_I2C1_SDA        GPIO_NUM_28   // I2C1：AXP2101(0x34) + 触摸(0x55)，1kΩ 上拉
#define BSP_PIN_I2C1_SCL        GPIO_NUM_29
#define BSP_I2C1_PORT           I2C_NUM_1

// 板载按键与中断
#define BSP_PIN_AXP_IRQ         GPIO_NUM_6
#define BSP_PIN_BOOT_KEY        GPIO_NUM_35

// I2C1 已知设备地址
#define BSP_I2C_ADDR_AXP2101    0x34          // PMIC：严禁误写
#define BSP_I2C_ADDR_FL51277_TP 0x55          // FL51277 Sitronix 触摸

// ESP32-P4 片内 LDO 通道
#define BSP_LDO_CHAN_PSRAM      2             // 1.8V PSRAM
#define BSP_LDO_CHAN_DSI_PHY    3             // 2.5V MIPI-DSI PHY
#define BSP_LDO_CHAN_SD_IO      4             // 3.3V MicroSD IO

// 原生竖屏物理分辨率
#define BSP_LCD_H_RES           440U
#define BSP_LCD_V_RES           1920U
