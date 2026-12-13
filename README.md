# CaseSubscreen — Monolith OS v4.0

> **Monolith 工业设计语言 · ESP32-P4 `440×1920` 60Hz 多模态触控桌面副屏 + 纯原生 Rust Windows 宿主引擎**

**CaseSubscreen** 是一套面向 PC 机箱内置长条竖屏（**ESP32-P4X rev3 + FL51277 10.11" `440×1920` RGB888 60Hz 触控屏**）与 Windows 11 桌面的极简工业级桌面伴侣系统。

电脑端采用 **100% 纯原生 Rust** 打造，**零浏览器内核 / 零 Electron / 零 WebView2 / 零额外监控软件（无需 HWiNFO / AIDA64 / RTSS）**，单文件 `.exe` 不足 **1 MB**，集成：
- **底层硬件直采引擎**：AMD Zen 1~5 PawnIO + AMD ADL2 + NVIDIA NVML + 原生 ETW 逐帧 1% Low + Win32 SysInfo
- **零分配 32 段 60Hz 声学频谱引擎**：WASAPI Loopback 1024-pt Radix-2 FFT + Windows SMTC 专辑封面提取 + GDI 中日韩歌名位图光栅化（非 AUD 模式 0.0% CPU 休眠）
- **智能场景导演（Auto-Pilot）**：基于游戏帧率 / 音乐播放 / 键鼠空闲 / 温控红警自动切换副屏模态与亮度
- **Windows 11 任务栏像素监控条（Pixel Bar）** + **440:1920 原生 Direct2D 悬浮副屏** + **按需拉起的 Monolith Studio 中控台**

---

## Monolith OS v4.0 五大功能模态

底部 5 槽工业 Dock（`01 MON | 02 AUD | 03 GAL | 04 PAD | 05 LIF`）直切，全部系统配置由 PC 端 **Monolith Studio** 统一管理，副屏 100% 聚焦展示与高频触控交互：

| 模态 | 名称 | 核心能力 |
| :--- | :--- | :--- |
| **`01 MON`** | **硬件遥测监控** | 内嵌 4 套高定表盘：`SWISS` 瑞士印刷大数字、`BRAUN` 博朗游标尺、`MATRIX` 点阵先锋、`AVIONICS` 航电姿态仪（再次点击 `MON` 或 Studio 一键切换） |
| **`02 AUD`** | **声学频谱 + Hi-Fi 中控** | 32×24 60Hz LED 点阵频谱、博朗立体声 VU 电平表、**ESP32-P4 硬件 JPEG 144×144 SMTC 专辑封面**、**零字库膨胀 DirectWrite/GDI 中日韩歌名显示**、实体切歌键与带刻度主音量推子 |
| **`03 GAL`** | **7MB 艺术画廊 + 翻页钟** | 双色调机械翻页钟 + 60 格博朗秒针游标尺 + 10 槽位 7MB FATFS 静态海报架（`432×1840` 硬件 JPEG）+ **拖入 `.gif` 自动编码 `MCLP` 硬件解码动态循环壁纸** |
| **`04 PAD`** | **工业 Macro Pad + 番茄钟** | 机械番茄钟（15/25/45/60m + 到点红警）+ 2×5 TE/博朗风机械键帽（一键切耳机/音箱、硬件麦静音红灯、截图、电源计划等），支持 Studio 一键切换 **`WORK / GAMING / CREATOR`** 3 套宏方案 |
| **`05 LIF`** | **像素生命 + 粒子反应堆** | 400MHz 芯片本地 60Hz 运算：温度/功耗驱动的 `MONO-BOT` 像素电子宠物（可点屏投喂爱心）↔ 物理重力沙漏 + 56 颗功耗驱动雷达粒子反应堆（触屏冲击波） |

---

## 核心工程亮点

- **双底色 + 五信号色**：`Pure Black #000000` 与 `Gallery White #FFFFFF` 双主题实时双向同步；5 套信号强调色（`LEICA RED` / `BRAUN AMBER` / `TITANIUM WHITE` / `COBALT` / `PHOSPHOR`）与独立 CPU/GPU 红警阈值（`60..100°C`）。
- **两级离线防烧屏守护**：PC 关机/休眠 USB 断连 30 秒自动平滑降暗至 8% 并切夜间翻页钟（不写 NVS）；断连 180 秒彻底息屏（`DISPOFF` + 0% 背光）；PC 通电或轻触屏幕瞬时唤醒。
- **双 OTA 分区 + 右侧 USB 口免拔线 2 秒高速 OTA**：4KB 流控分块 + 硬件 PSA SHA-256 逐字节校验 + 屏幕实时进度条 + 启动自检失败自动回滚。
- **极致轻量与零干扰**：Direct2D 软件 WARP 渲染（0 显存占用、绝不干扰游戏帧率）；Studio 关闭即释放全部渲染资源；支持 `WM_DROPFILES` 拖入任意图片/GIF 直传副屏。

---

## 系统架构

```mermaid
flowchart LR
    subgraph PC["Windows Host — case-subscreen-agent.exe (~960 KB Pure Rust)"]
        S["Sensors & Media\nPawnIO · ADL2 · NVML · ETW FPS · WASAPI FFT · SMTC"]
        AP["Auto-Pilot & Macro Engine\nScene Director · PolicyConfig · SendInput · WIC/GIF"]
        TB["Taskbar Pixel Bar\nUpdateLayeredWindow Bitmap"]
        DW["Desktop Floating Subscreen\n440:1920 WARP Direct2D"]
        ST["Monolith Studio (On-Demand)\nDock · Theme · Auto-Pilot · Drag&Drop · OTA Lab"]
        S --> AP
        AP --> TB
        AP --> DW
        AP --> ST
    end

    subgraph MCU["ESP32-P4X + FL51277 440x1920 60Hz"]
        CDC["TinyUSB HS CDC ACM\nTelemetry · 30Hz Audio · Cover Art · CJK Bitmap · Gallery/GIF · OTA"]
        HW["ESP32-P4 Hardware Engines\nPPA 180° · HW JPEG · 32MB PSRAM · 7MB FATFS · Dual OTA"]
        UI["LVGL 9 Monolith OS v4.0\nMON · AUD · GAL · PAD · LIF @ 60Hz"]
        CDC <--> HW <--> UI
    end

    AP <-- "USB 2.0 HS CDC" --> CDC
```

---

## 快速开始

### 一、构建与运行 Windows 上位机（Rust）

> **环境要求**：Rust (`stable-x86_64-pc-windows-gnu` 或 `msvc`)。读取 AMD Zen CPU 温度/功耗需本机已安装 [PawnIO](https://pawnio.eu/) 驱动并以管理员权限运行。

```powershell
cd host-agent-rs
cargo build --release --locked --offline
```

常用启动参数：
```powershell
# 日常托盘 + 任务栏像素条（推荐）
.\target\release\case-subscreen-agent.exe --taskbar

# 同时打开任务栏像素条 + 竖屏悬浮副屏 + Monolith Studio 中控台
.\target\release\case-subscreen-agent.exe --taskbar --open-screen --studio

# 导出 6 面板高清 UI 预览长图（target/ui-preview/monolith_v4_showcase.png）
cargo test --release --locked --offline export_ui_preview -- --ignored --nocapture
```

### 二、构建与刷写 ESP32-P4 固件（ESP-IDF 6.1）

```powershell
# 首次刷入前先备份。插左侧 UART 口，确认目标板并按提示输入实际端口号
.\tools\flash_monolith.ps1 -Port COM3 -FullFlash

# 后续升级用右侧 USB 口，等待重启后核对实际运行槽位
.\tools\flash_monolith.ps1 -Port COM4
```

---

## 通信协议简览（USB CDC `115200 8N1`）

升级顺序建议先更新 Studio 和脚本，再用新脚本升级固件。端口未知、缺少工具或镜像时会停止。Studio 在 UART 模式下需要输入 `FLASH` 并确认端口，USB 监控口仅允许 OTA。写入成功后缺少运行槽位会报告启动未确认。

设备握手在 PONG 的槽位后追加 `M2` 能力标记。新主机连接旧固件时保留 `$M`，不发送临时调光，也不在缺少槽位清单时尝试上传或清空。新固件兼容旧主机的 14 字段遥测。

所有控制行以 `$` 开头、以 `*XX\n`（8 位 ASCII 异或校验）结尾：

| 帧类型 | 示例 | 说明 |
| :--- | :--- | :--- |
| 硬件监控 (`$M`) | `$M,cpu_u,cpu_t,...,fps,fps1*XX\n` | CPU / GPU / VRAM / RAM / FPS / 1% Low 实时遥测 |
| 有效位遥测 (`$M2`) | `$M2,mask,cpu_u,cpu_t,...,fps,fps1*XX` | 十进制掩码，位 0 到 13 对应原有 14 字段，缺失项显示 `--` |
| 临时背光 | `$DIM,1*XX` / `$DIM,0*XX` | 限制到 35% 或恢复用户亮度，不写入偏好和 NVS |
| 画廊清单与清空 | `$GAL_LIST*XX` / `$GAL_CLEAR*XX` | 清单返回十位占用掩码及动态壁纸标志。清空以 `$GAL_CLEARED` 确认 |
| 模态与表盘 (`$MODE`/`$P`) | `$MODE,1*XX` / `$P,2*XX` | 切换 5 模态 Dock（`0..4`）或 `MON` 内 4 款表盘（`0..3`） |
| 声学与媒体 (`$A`/`$MEDIA`) | `$A,<32_b36>,pL,pR,vol,mute*XX` | 30Hz 32 段频谱、立体声 VU、主音量与播放进度 |
| 封面与中日韩歌名 (`$ART_PUT`/`$NP_BMP`) | `$ART_PUT,<bytes>*XX` / `$NP_BMP,216,72,7776*XX` | 144×144 硬件 JPEG 专辑封面与 216×72 A4 抗锯齿歌名位图 |
| 7MB 画廊与动态 GIF (`$GAL_PUT`/`$CLIP_PUT`) | `$GAL_PUT,<slot>,<sz>,<sha256>*XX` / `$CLIP_PUT,<sz>,<sha256>*XX` | 4KB ACK 流控 + SHA-256 校验静态海报 / `MCLP` 动态壁纸上传 |
| 宏键盘与方案 (`$PAD`/`$PAD_CFG`/`$ACT`) | `$PAD_CFG,<slot>,<custom>,<title>\|<sub>*XX` | 麦克风状态 0 为开启、1 为静音、2 为未知。触屏请求等待主机回读 |
| 时钟/主题/背光/电源 (`$TIME`/`$C`/`$B`/`$S`) | `$TIME,2026,12,12,19,30,0,6*XX` / `$S,LIGHT,1*XX` | 日历同步、主题色与红警、CIE 调光、休眠与 180° 倒装 |
| 免拔线高速 OTA (`$OTA_BEGIN`) | `$OTA_BEGIN,<bytes>,<sha256>*XX\n` | 右侧 USB 口 4KB 流控高速写入另一 OTA 分区并校验重启 |

---

## 延伸文档

- [架构设计、协议规范与工程细节（ARCHITECTURE.md）](docs/ARCHITECTURE.md)
- [ESP32-P4 到货验收与原厂备份指南（ARRIVAL_CHECKLIST.md）](docs/ARRIVAL_CHECKLIST.md)
- [Windows 上位机模块说明（host-agent-rs/README.md）](host-agent-rs/README.md)
- [ESP32-P4 固件模块说明（firmware/README.md）](firmware/README.md)
