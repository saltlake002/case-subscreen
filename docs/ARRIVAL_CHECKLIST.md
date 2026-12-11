# 到货验收、原厂备份与一期固件上板指南

> 商家已完成开发板、10.11 寸 FL51277 屏幕及转接排线的出厂适配与点亮测试（开箱即用，**无需修改任何硬件电路**）。
> 项目统一根目录：`D:\Project\case-subscreen`

---

## 一、安全操作提醒

1. **严禁带电插拔排线**：如需重新插拔 FPC 排线，必须先拔掉所有 USB 线并确认无电池供电。
2. **保护屏幕模组与排线**：不要按压屏幕背面驱动 IC 或折弯排线弯折区。
3. **分清两个 Type-C 口**：
   - 靠左丝印 **`UART`** 口：烧录、备份 Flash、查看串口日志（ESP32-P4 USB-Serial-JTAG）。
   - 靠右丝印 **`USB`** 口：USB 2.0 高速 OTG（TinyUSB CDC ACM），**自研固件通过此口接收电脑端硬件监控数据与远程同步指令**（同时也可给整板供电）。

---

## 二、标准上板四步走

### 第 1 步：验证原厂出厂状态（先不刷机）
1. 用支持数据传输的 Type-C 线连接开发板 **`UART`** 口至电脑（或先插 5V/2A 供电）。
2. 确认屏幕正常点亮、画面无竖线/缺行、触摸响应正常。
3. 打开 Windows「设备管理器 → 端口（COM 和 LPT）」，记录 `USB 串行设备 (COMx)` 的端口号（例如 `COM5`）。

### 第 2 步：完整备份原厂 Flash 镜像（强烈建议先做！）
在刷入自研固件前，**二选一**完成原厂整片 Flash 备份（自动识别 16MB/32MB 并生成 SHA-256 校验，保存至 `backups/` 目录）：

- **方式 A（推荐 · 控制中心一键操作）**：
  左键点击右下角托盘图标打开 **Monolith Studio** → 切换到 `03 FIRMWARE LAB` → 选中 `UART` 对应的 `COMx` → 点击 **`BACKUP FACTORY FLASH / 备份原厂固件`**（刷写期间会自动通过端口租约暂停串口监控）。
- **方式 B（命令行脚本）**：
  ```powershell
  cd D:\Project\case-subscreen\tools
  .\backup_factory_flash.ps1 -Port COMx
  ```
> 以后任何时候想恢复商家出厂固件，可在控制中心点击 **`SELECT BACKUP / 选择备份恢复`**，或执行：
> `.\restore_factory_flash.ps1 -Port COMx -BackupFile "..\backups\factory_esp32p4_xxx.bin"`

### 第 3 步：烧录自研 Monolith Suite v2.0 固件（LVGL 60Hz）
- **方式 A（推荐 · 控制中心一键烧录）**：
  在 `03 FIRMWARE LAB` 确认目标串口 `COMx` 已选中且固件已就绪，点击 **`FLASH MONOLITH FIRMWARE`**。
- **方式 B（ESP-IDF 命令行烧录并看日志）**：
  ```powershell
  . D:\Tool\Espressif\env_idf61.ps1
  cd D:\Project\case-subscreen\firmware
  idf.py -p COMx flash monitor
  ```

**上电即见效果（内置离线演示模式）**：
- 未连接电脑端采集程序时，屏幕自动运行平滑离线 **DEMO** 模式，可直接验证：
  - 60Hz 原生 440×1920 竖屏清晰度、无撕裂、无高灰阶竖线
  - 触摸左右滑动 / 点击底部 5-Tab 导航栏切换 **5 个页面**（`01 SWISS` / `02 BRAUN` / `03 MATRIX` / `04 HUD` / `05 CONTROL`）
  - 在 `05 CONTROL` 页拖动滑块或点击预设实时调节 SY7200 25kHz PWM 背光（开机默认 45% 柔和亮度，并防抖写入 NVS 记忆）

### 第 4 步：连接电脑端原生监控采集程序
1. 将数据线改插（或加接第二根线）到开发板丝印 **`USB`** 口（Windows 10/11 免驱识别为 `USB 串行设备 (COMy)`）。
   > 开发调试期推荐双线并行：`UART` 口看 ESP-IDF 日志，`USB` 口传输监控数据与控制指令；日常装机只需接 **`USB`** 口一根线即可同时供电 + 通信。
2. 确认 Windows 原生 Rust 守护进程已在运行（推荐部署到 `Program Files` 并开启开机静默自启）：
   - 一键测试编译、原子部署并热重启：`.\host-agent-rs\scripts\deploy.ps1 -EnsureAutostart -OpenStudio`
   - 终端诊断采样：`.\host-agent-rs\target\release\case-subscreen-agent.exe --dry-run --once | Out-Host`
3. 副屏通过 `$PING / $PONG` 握手成功后，会自动完成全量同步：
   - 顶部状态点由素白 `DEMO` 切换为当前主题色 `LIVE`，进入实时监控；
   - 自动同步上位机的 **表盘选择（`$P`）、背光亮度（`$B`）、5 套主题信号色与 CPU/GPU 红警温度阈值（`$C`，自动写 NVS 记忆）以及本机 CPU/GPU 硬件铭牌（`$N`）**；
   - 后续在 Monolith Studio 中切换表盘、信号色、温控阈值或亮度时，实体副屏与桌面悬浮窗实时联动生效；断开 USB 超过 7.5 秒后优雅切入 `WAIT` 待机态，重连后自动恢复。
