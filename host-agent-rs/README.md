# CaseSubscreen Host Agent (Pure Native Rust)

纯原生 Windows 硬件监控后台托盘程序、任务栏像素条、竖屏浮窗与按需中控台（单文件可执行程序，硬件采集按需使用系统和驱动提供的 DLL）。

## 功能模块

| 模块 | 文件 | 职责 |
| :--- | :--- | :--- |
| **硬件直采** | `amd_pawnio.rs` / `amd_adl.rs` / `nvml.rs` / `etw_fps.rs` / `sys_info.rs` | AMD Zen 1~5 CPU（PawnIO `Tctl/Tdie` + RAPL + APERF/MPERF 睿频）、AMD ADL2、NVIDIA NVML、原生 Windows ETW（DXGI/D3D9 零注入逐帧 FPS & 1% Low，免装 RTSS）、Win32 CPU/RAM |
| **USB 串口链路** | `serial_link.rs` / `metrics.rs` | 自动识别 USB CDC 串口（跳过蓝牙虚拟口、`RTS=0` 防误复位）、`$PING/$PONG` 握手、`$M/$P/$B` 协议编码 |
| **任务栏像素条** | `taskbar_pixel.rs` | Win11 底部任务栏 `UpdateLayeredWindow` 逐像素透明渲染、手工 `5×7`/`3×5` 像素字库、3 种底衬风格、28 列双通道像素波形、全屏自动隐藏 |
| **桌面悬浮副屏** | `desktop_widget.rs` / `desktop_render.rs` | `440:1920` 无框圆角浮窗，纯 CPU Direct2D WARP 渲染，1:1 同步 Monolith 5 页表盘，支持滚轮等比缩放与多屏工作区适配 |
| **Monolith Studio** | `studio_window.rs` | 按需创建的 `960×640` 原生控制中心（外观主题/温控红警、实时传感/协议帧诊断、原厂备份/刷机/自启实验室），关窗即释放渲染资源 |
| **系统托盘与图标** | `tray.rs` / `build.rs` | `SM_CXSMICON` 像素精确点阵 `M` 托盘图标、`TaskbarCreated` 重启自恢复、纯 Rust COFF `.rsrc` 多分辨率应用图标嵌入 |
| **持久化状态** | `widget_state.rs` | `%LOCALAPPDATA%\CaseSubscreen\widget.ini` 进程内锁 + 临时文件原子写入，400ms 滑块防抖落盘 |

## 命令行参数

```text
case-subscreen-agent.exe [选项]
  (无参数)        后台托盘模式（按上次配置自动恢复任务栏像素条，自动探测 USB 副屏）
  --taskbar       强制启用 Windows 底部任务栏像素监控条
  --open-screen   启动后直接显示 440:1920 桌面悬浮副屏
  --studio        启动后直接打开 Monolith Studio 控制中心
  --port COMx     手动指定副屏串口
  --hz <1.0>      采集推送频率 Hz（默认 1.0，范围 0.2~10）
  --demo          输出平滑模拟监控数据
  --dry-run       仅在终端打印采集结果与协议帧，不连接串口
  --once          采样校准后输出 1 帧并退出
  --console       强制开启控制台日志窗口
```

## 本机性能复测

已安装的 Agent 运行时，在本目录执行以下命令。第一条只观察现有进程，第二条需要管理员终端，会在测试进程中另外读取真实硬件约一分钟。请分开运行，避免让诊断负载影响常驻数据。两者均在终端输出 CSV 路径。

```powershell
.\scripts\measure_resident.ps1 -Seconds 120 -Step 5
cargo test --release --locked --offline baseline::readers -- --exact --ignored --nocapture
```

参见 [9850X3D 与 RX 7800 XT 性能基线](../docs/WINDOWS_AGENT_BASELINE_66486e8.md)，其中记录了窗口状态、采样口径和测量限制。

## 构建、一键热部署与自启

```powershell
# 一键测试 + 编译 Release + SHA-256 原子部署到 Program Files + 无缝热重启（推荐日常迭代使用）
.\scripts\deploy.ps1

# 仅编译 Release 单文件（已开启 opt-level="z" + LTO + strip）
cargo build --release --locked --offline

# 注册当前用户登录时的最高权限自启（也可在 Studio 中一键操作）
.\scripts\install_autostart.ps1

# 取消登录自启
.\scripts\uninstall_autostart.ps1
```

安装脚本通过 UAC 将经过 SHA-256 核对的程序复制到 `%ProgramFiles%\CaseSubscreen`，并将任务的启动路径和工作目录指向该受保护目录。使用 `.\scripts\deploy.ps1` 或在 Monolith Studio `04 · AUTOSTART & DEPLOY` 中点击 **UPDATE & RESTART**，可自动完成哈希校验、原子替换并无缝热重启至安装目录最新版本；使用 `.\scripts\install_autostart.ps1 -Mode Check` 可检查注册状态。
