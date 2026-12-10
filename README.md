# CaseSubscreen — Monolith PC Hardware Monitor

> **Monolith 工业设计语言 · ESP32-P4 `440×1920` 60Hz 竖屏固件 + 纯原生 Rust Windows 采集端、任务栏像素条与桌面中控台**

**CaseSubscreen** 是一套面向 PC 机箱内置长条竖屏（**ESP32-P4X + FL51277 10.11" `440×1920` RGB888 60Hz 触控屏**）与 Windows 11 桌面的极简硬件性能监控系统。

电脑端采用 **100% 纯原生 Rust** 打造，**零浏览器内核 / 零 Electron / 零 WebView2 / 零额外监控软件（无需 HWiNFO / AIDA64）**，单文件 `.exe` 仅 **~672 KB**，集成了：
- **底层硬件直采引擎**（AMD Zen 1~5 PawnIO + AMD ADL2 + NVIDIA NVML + 原生 ETW 逐帧 1% Low + Win32 SysInfo，**免装 RTSS**）
- **Windows 11 任务栏像素监控条（Pixel Bar）**（逐像素透明融入任务栏、全屏自动隐藏）
- **440:1920 原生无框桌面悬浮副屏**（与实体 ESP32-P4 副屏 1:1 同源 Monolith 5 页表盘）
- **按需拉起、关窗即释放的 Monolith Studio 控制中心**（外观主题、串口诊断、一键原厂备份与刷机）

---

## 核心亮点

### 1. Monolith 工业视觉体系（拒绝卡片堆砌）
- **4 款无卡片表盘 + 1 页控制面板**（实体副屏与桌面悬浮副屏完全同步）：
  - `01 · SWISS` — 瑞士国际主义印刷排版，超大留白与超细标尺分割线
  - `02 · BRAUN` — 博朗精密游标卡尺与水平标度仪表
  - `03 · MATRIX` — Nothing / 点阵先锋 LED 像素阵列与点阵历史曲线
  - `04 · AVIONICS` — 航电垂直光轴姿态仪与对称推力条
  - `05 · CONTROL` — 亮度滑块、快捷预设、表盘切换与连接状态
- **5 套信号主题色**：`LEICA RED (#E52521)`、`BRAUN AMBER (#F59E0B)`、`TITANIUM WHITE (#F5F5F3)`、`COBALT (#38BDF8)`、`PHOSPHOR (#22C55E)`，以及可自定义的 CPU/GPU 独立温控红警阈值（`60°C ~ 100°C`）。
- **自定义硬件铭牌自动识别**：通过 CPUID / ADL2 / NVML 自动读取真实 CPU 与 GPU 型号（例如 `9850X3D` / `RX 7800 XT`）。

### 2. Windows 11 底部任务栏像素监控条（Pixel Bar）
- 基于 Win32 `UpdateLayeredWindow` 逐像素 Alpha 合成与手工 `5×7` / `3×5` 整数位图字体，边缘 100% 锐利无模糊。
- **3 种像素底衬风格**：`GLASS PIXEL`（无底框纯像素融入透明任务栏）、`OBSIDIAN BAY`（黑曜石切角像素槽）、`CRT MATRIX`（点阵背板）。
- **4 模块点阵仪**：CPU 温度/功耗/20 列点阵负载条 · GPU 温度/功耗/20 列点阵负载条 · RAM/VRAM（进游戏自动切大字 FPS & 1% Low）· 28 列双通道实时像素示波器。
- 支持**水平拖动微调**、**紧凑模式**、**双击直达 Studio**，以及**全屏游戏/视频自动隐藏**。

### 3. 极致轻量与稳定性设计
- **纯 CPU Direct2D WARP 渲染（`D2D1_RENDER_TARGET_TYPE_SOFTWARE`）**：浮窗与主控台 0 显存占用、不加载硬件 GPU D3D 驱动、绝不干扰游戏帧率，从原理上杜绝显卡驱动 TDR。
- **按需生命周期**：Monolith Studio 关闭即销毁渲染目标并退出线程；系统托盘支持 `TaskbarCreated`（Explorer 重启自恢复）；`widget.ini` 支持进程内互斥锁与临时文件原子落盘。
- **单文件自带高清多分辨率图标**：纯 Rust `build.rs` 直接生成 Windows x64 COFF `.rsrc` 图标段嵌入 `.exe`，零外部 `windres.exe` / `rc.exe` 依赖。

### 4. ESP32-P4 实体副屏固件（LVGL 9）
- 原生竖屏 **`440×1920` RGB888 @ 60Hz**（MIPI-DSI 2-Lane，APLL `71.57 MHz`，PPA 硬件脏区加速 + 双缓冲防撕裂）。
- 共享 `I2C1` Sitronix `0x55` 触摸驱动（安全保护同总线 AXP2101 电源芯片与共用复位脚）。
- 25 kHz PWM 无级调光与 NVS 表盘/亮度掉电记忆。
- USB 2.0 CDC 仅需 `~75 B/s`（1 Hz）极简行协议，ESP32-P4 本地 30 Hz 指数阻尼插值渲染，断连自动切离线优雅演示。

---

## 系统架构

```mermaid
flowchart LR
    subgraph PC["Windows Host — case-subscreen-agent.exe (~672 KB Pure Rust)"]
        S["Sensors\nPawnIO Zen1-5 · ADL2 · NVML · Native ETW · Win32"]
        W["Telemetry Worker\n1 Hz Event-Driven · Native ETW Frame Stream"]
        TB["Taskbar Pixel Bar\nUpdateLayeredWindow Bitmap Engine"]
        DW["Desktop Floating Subscreen\n440:1920 WARP Direct2D"]
        ST["Monolith Studio (On-Demand)\nAppearance · Device · Firmware Lab"]
        TR["System Tray\n16x16 Pixel-Exact M Icon"]
        S --> W
        W --> TB
        W --> DW
        W --> ST
        TR --> ST
        TR --> TB
        TR --> DW
    end

    subgraph MCU["ESP32-P4X + FL51277 440x1920 60Hz"]
        CDC["TinyUSB CDC ACM\n$M / $P / $B / $PING"]
        UI["LVGL 9 Monolith UI\n30 Hz Damping · 5 Pages · NVS"]
        CDC --> UI
    end

    W -- "USB 2.0 CDC 115200 8N1 (~75 B/s)" --> CDC
```

---

## 目录结构

```text
case-subscreen/
├── firmware/                  # ESP32-P4 LVGL 9 竖屏监控固件（ESP-IDF 6.1）
│   ├── components/
│   │   ├── esp_lcd_fl7703/    # MIPI-DSI DCS 通用命令驱动
│   │   ├── bsp_display/       # FL51277 60Hz 屏驱 + SY7200 25kHz PWM + PPA 双缓冲
│   │   └── bsp_touch/         # 共享 I2C1 Sitronix 0x55 电容触控驱动
│   └── main/
│       ├── core/              # 数据模型、30Hz 阻尼插值器、60s 历史与 NVS
│       ├── comm/              # USB CDC 串口行协议解析与握手
│       └── ui/                # Monolith 4 表盘 + 控制页与自制 4bpp 抗锯齿字体
├── host-agent-rs/             # 【主力】纯原生 Rust Windows 上位机（~672 KB 单文件）
│   ├── assets/                # AMDFamily17.bin（PawnIO）与 monolith.ico
│   ├── scripts/               # 最高权限开机静默自启安装/卸载脚本
│   ├── build.rs               # 纯 Rust COFF .rsrc 多分辨率图标嵌入器
│   └── src/                   # 硬件直采、串口、托盘、像素任务栏、竖屏浮窗、Studio
├── host-agent/                # 早期 Python 原型脚本（归档参考）
├── preview/                   # 1:1 440x1920 浏览器静态视觉预览页
├── tools/                     # ESP32-P4 原厂 16/32MB Flash 一键备份与无损恢复脚本
└── docs/
    ├── ARCHITECTURE.md        # 详细架构、通信协议与工程避坑说明
    └── ARRIVAL_CHECKLIST.md   # 开发板到货验收、备份与上板四步清单
```

---

## 快速开始

### 一、构建并运行 Windows 上位机（Rust）

> **环境要求**：Rust (`stable-x86_64-pc-windows-gnu` 或 `msvc`)。若需读取 AMD Zen CPU 温度与封装功耗，本机需已安装 [PawnIO](https://pawnio.eu/) 驱动并以管理员权限运行。

```powershell
cd host-agent-rs
cargo build --release
```

编译产物位于 `host-agent-rs\target\release\case-subscreen-agent.exe`（独立单文件，可复制到任意目录运行）。

**常用启动方式**：
```powershell
# 1. 日常托盘 + 任务栏像素监控条（推荐）
.\target\release\case-subscreen-agent.exe --taskbar

# 2. 同时打开任务栏像素条 + 竖屏悬浮副屏 + Monolith Studio 中控台
.\target\release\case-subscreen-agent.exe --taskbar --open-screen --studio

# 3. 终端单次采样诊断（打印所有传感器数值与协议帧）
.\target\release\case-subscreen-agent.exe --once | Out-String
```

**快捷交互**：
- **双击任务栏像素条** / **右键托盘图标** → 打开 **Monolith Studio**；
- **右键任务栏像素条** → 切换 3 种像素底衬风格、紧凑模式、锁定/归位位置；
- **桌面竖屏浮窗** → 任意处拖动、滚轮等比缩放、底部 5 标签切页、右键切换置顶/穿透/不透明度；
- **开机免 UAC 自启** → 在 Studio 的 `03 FIRMWARE LAB` 中一键点击 `ENABLE AUTOSTART`。

### 二、构建与烧录 ESP32-P4 固件

> **重要**：首次刷机前，建议先通过 Studio 的 `03 FIRMWARE LAB` 或 [tools/backup_factory_flash.ps1](tools/backup_factory_flash.ps1) 对原厂 Flash 做整片备份。

```powershell
# 激活 ESP-IDF 6.1 环境后
cd firmware
idf.py build
idf.py -p COMx flash monitor
```

更完整的硬件核对、原厂备份与恢复步骤请参阅 [docs/ARRIVAL_CHECKLIST.md](docs/ARRIVAL_CHECKLIST.md) 与 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。

---

## 通信协议简览（USB CDC `115200 8N1`）

所有下行帧以 `$` 开头、以 `*XX\n`（ASCII 异或校验和）结尾：

| 帧类型 | 示例 | 说明 |
| :--- | :--- | :--- |
| 实时监控帧 (`$M`) | `$M,18.2,47.5,4850,38.4,12.0,39.0,2120,28.0,2.40,16.0,14.20,32.0,144,118*XX\n` | CPU占用/温度/频率/功耗、GPU占用/温度/频率/功耗、VRAM、RAM、FPS、1% Low |
| 切换表盘 (`$P`) | `$P,0*XX\n` | `0=SWISS`, `1=BRAUN`, `2=MATRIX`, `3=AVIONICS`, `4=CONTROL` |
| 远程调光 (`$B`) | `$B,45*XX\n` | 背光亮度百分比 `15..100`（自动写入 NVS 记忆） |
| 自动发现握手 | PC 发 `$PING\n` → 副屏回 `$PONG,case-subscreen\n` | 上位机仅自动探测 USB 串口，且 `RTS=0` 防误复位 |

---

## 延伸文档

- [架构设计、协议规范与工程细节（ARCHITECTURE.md）](docs/ARCHITECTURE.md)
- [ESP32-P4 到货验收与原厂备份指南（ARRIVAL_CHECKLIST.md）](docs/ARRIVAL_CHECKLIST.md)
- [Windows 上位机模块说明（host-agent-rs/README.md）](host-agent-rs/README.md)
- [ESP32-P4 固件模块说明（firmware/README.md）](firmware/README.md)
