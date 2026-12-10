# 到货验收、原厂备份与一期固件上板指南

> 商家已完成开发板、10.11 寸 FL51277 屏幕及转接排线的出厂适配与点亮测试（开箱即用，**无需修改任何硬件电路**）。
> 项目统一根目录：`D:\Project\case-subscreen`

---

## 一、安全操作提醒

1. **严禁带电插拔排线**：如需重新插拔 FPC 排线，必须先拔掉所有 USB 线并确认无电池供电。
2. **保护屏幕模组与排线**：不要按压屏幕背面驱动 IC 或折弯排线弯折区。
3. **分清两个 Type-C 口**：
   - 靠左丝印 **`UART`** 口：烧录、备份 Flash、查看串口日志（ESP32-P4 USB-Serial-JTAG）。
   - 靠右丝印 **`USB`** 口：USB 2.0 高速 OTG，**自研一期固件用此口接收电脑端硬件监控数据**（同时也可给整板供电）。

---

## 二、标准上板四步走

### 第 1 步：验证原厂出厂状态（先不刷机）
1. 用支持数据传输的 Type-C 线连接开发板 **`UART`** 口至电脑（或先插 5V/2A 供电）。
2. 确认屏幕正常点亮、画面无竖线/缺行、触摸响应正常。
3. 打开 Windows「设备管理器 → 端口（COM 和 LPT）」，记录 `USB 串行设备 (COMx)` 的端口号（例如 `COM5`）。

### 第 2 步：完整备份原厂 Flash 镜像（强烈建议先做！）
在刷入自研固件前，执行一键备份脚本（自动识别 16MB/32MB 并计算 SHA256，备份保存到 `backups/` 目录）：
```powershell
cd D:\Project\case-subscreen\tools
.\backup_factory_flash.ps1 -Port COMx
```
> 以后任何时候想恢复商家出厂固件，只需执行：
> `.\restore_factory_flash.ps1 -Port COMx -BackupFile "..\backups\factory_esp32p4_xxx.bin"`

### 第 3 步：烧录一期自研极简硬件监控固件（LVGL 60Hz）
```powershell
. D:\Tool\Espressif\env_idf61.ps1
cd D:\Project\case-subscreen\firmware
idf.py -p COMx flash monitor
```
**上电即见效果（内置离线演示模式）**：
- 未连接电脑端采集程序时，屏幕自动运行**演示模式**，展示平滑跳动的极简大字号监控数据、实时细线曲线与页面交互，可直接验证：
  - 60Hz 原生 440×1920 竖屏显示清晰度、无撕裂、无高灰阶竖线
  - 触摸左右滑动 / 点击底部导航栏切换「总览 / 深度指标 / 亮度与控制」3 个页面
  - 触摸滑动亮度条实时无级调节 SY7200 25kHz PWM 背光（开机默认 45% 柔和亮度）

### 第 4 步：连接电脑端极简监控采集程序
1. 将另一根 Type-C 线（或拔下后改插）连接到开发板丝印 **`USB`** 口（USB 2.0 OTG，Windows 10/11 免驱识别为第二个 `USB 串行设备 (COMy)`）。
   > 注：一期固件也支持直接通过 `UART` 口接收同一协议的监控数据，**一根线也能直接跑通**；开发调试期推荐 `UART` 看日志 + `USB` 传监控数据。
2. 启动纯原生 Rust 托盘采集程序（仅 387 KB，已实测对齐 HWiNFO64）：
   - 右键以管理员身份运行 [case-subscreen-agent.exe](file:///D:/Project/case-subscreen/host-agent-rs/target/release/case-subscreen-agent.exe)（常驻右下角托盘，无黑框窗口，自动 `$PING/$PONG` 发现串口）。
   - 或运行 [install_autostart.ps1](file:///D:/Project/case-subscreen/host-agent-rs/scripts/install_autostart.ps1) 注册开机最高权限静默自启（无 UAC 弹窗）。
   - 终端诊断命令：`.\host-agent-rs\target\release\case-subscreen-agent.exe --dry-run | Out-Host`
3. 副屏收到首帧数据包后，顶部状态点自动从 `DEMO` 变为绿色 `LIVE`，无缝切换为真实硬件监控；右键托盘图标还可随时远程切页与调节亮度。断开连接超过 5 秒后副屏自动优雅提示离线/待机。
