# CaseSubscreen 固件（ESP32-P4X + FL51277 + LVGL 9）

面向 **ESP32-P4X + ESP32-C5 AIBox R3** 与 **10.11" `440×1920` FL51277 RGB888 60Hz In-Cell 触控屏** 打造的 Monolith 5 页机箱副屏固件。

## 模块划分

- `components/esp_lcd_fl7703/`：MIPI-DSI DCS 通用命令驱动组件。
- `components/bsp_display/`：FL51277 2-Lane (`0xA4=0x31`) + APLL `71.57 MHz` (60Hz) + SY7200 25 kHz LEDC PWM 背光 + PPA 脏区硬件直写与双缓冲防撕裂 LVGL 9 桥接（含 L2 Cache 同步）。
- `components/bsp_touch/`：共享 `I2C1`（GPIO28/29，保护同总线 AXP2101 `0x34`）+ Sitronix `0x55` TDDI 触控驱动（不翻转共用复位脚 GPIO26，防粘连与启动竞态）。
- `main/core/`：监控数据模型、线程安全存储、30 Hz 指数阻尼插值器、60 秒历史环形缓冲与 NVS 持久化（记忆亮度与当前表盘）。
- `main/comm/`：低耦合文本行协议（`$M,...*XX\n`、`$B`、`$P`、`$PING`/`$PONG`）+ TinyUSB CDC ACM（开发板丝印 `USB` 口）。
- `main/ui/`：Monolith 黑白红工业视觉体系与 5 个独立 LVGL 页面（`01 SWISS` / `02 BRAUN` / `03 MATRIX` / `04 AVIONICS` / `05 CONTROL`）+ 自制 4bpp 抗锯齿大字库（`font_monolith_{144,96,44}.c`）。

## 构建与烧录

```powershell
# 激活 ESP-IDF 6.1 环境后
cd firmware
idf.py build
idf.py -p COMx flash monitor
```

> 产物大小参考：`build/case_subscreen_monitor.bin` 约 `914 KB`（App 分区剩余 ~85%）。
