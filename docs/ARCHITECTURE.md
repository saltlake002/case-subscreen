# CaseSubscreen 架构、协议与工程设计文档

本文档记录 `CaseSubscreen` 在硬件适配、通信协议、Windows 原生渲染与长期稳定性方面的关键设计决策。

---

## 1. 硬件与嵌入式固件架构（ESP32-P4）

### 1.1 显示子系统（`firmware/components/bsp_display`）
- **面板规格**：高信 10.11" `440 × 1920`（竖屏原生），驱动 IC `FL51277`，MIPI-DSI **2-Lane**（初始化寄存器 `0xA4 = 0x31`）。
- **像素时钟与防撕裂**：使用 ESP32-P4 APLL 生成精确 `71.57 MHz` 像素时钟达成 60Hz 刷新率；通过 PSRAM 双帧缓冲 + PPA 硬件加速进行脏区传输，并在传输前后做好 L2 Cache 同步。
- **背光控制**：SY7200 恒流驱动，采用 `25 kHz` 高频 LEDC PWM 调光（避免人耳啸叫与相机频闪），范围 `15% ~ 100%`，并持久化到 NVS。

### 1.2 触控子系统（`firmware/components/bsp_touch`）
- **共享总线安全**：触控 IC（Sitronix `0x55`）与主板电源管理芯片 AXP2101（`0x34`）共享 `I2C1`（GPIO28/29）及复位线路（GPIO26）。
- 驱动初始化期间**严禁主动拉低 GPIO26**，避免导致 AXP2101 异常掉电或总线锁死；同时对启动期未就绪和手指抬起粘连状态做了容错复位。

### 1.3 渲染解耦（`firmware/main/core` + `main/ui`）
- 上位机每秒仅推送 1 帧原始硬件数据（约 75 字节），副屏本地以 **30 Hz 指数阻尼插值**平滑驱动所有数字、标尺游标与波形曲线。
- 所有 LVGL 标签与进度条均带有“变化守卫（change-guarded）”辅助封装，数值无变化时不触发脏区重绘。

---

## 2. 串口通信协议（USB 2.0 CDC ACM）

- **物理接口**：开发板丝印 `USB` 口（TinyUSB CDC ACM），`115200 8N1`。
- **防误复位**：上位机打开串口时强制设置 `DTR=1, RTS=0`，避免误触 ESP32-P4 自动下载/复位电路。
- **校验规则**：对 `$` 与 `*` 之间的所有 ASCII 字节逐字节异或（XOR），以两位大写十六进制拼在 `*` 后，以 `\n` 结束。

### 下行帧格式（PC → ESP32-P4）

1. **硬件监控数据帧 (`$M`)**：
   ```text
   $M,<cpu_u>,<cpu_t>,<cpu_f>,<cpu_p>,<gpu_u>,<gpu_t>,<gpu_f>,<gpu_p>,<vram_u>,<vram_t>,<ram_u>,<ram_t>,<fps>,<fps1>*XX\n
   ```
   - `cpu_u` / `gpu_u`：使用率（`%`）
   - `cpu_t` / `gpu_t`：温度（`°C`）
   - `cpu_f` / `gpu_f`：核心频率（`MHz`）
   - `cpu_p` / `gpu_p`：功耗（`W`）
   - `vram_u` / `vram_t` / `ram_u` / `ram_t`：显存与内存（`GB`）
   - `fps` / `fps1`：实时帧率与 1% Low 帧率（非游戏时为 `0`）

2. **切换表盘 (`$P`)**：`$P,<0..4>*XX\n`
3. **调节亮度 (`$B`)**：`$B,<15..100>*XX\n`
4. **设备发现握手**：PC 发送 `$PING\n`，设备回复 `$PONG,case-subscreen\n`。

---

## 3. Windows 原生上位机工程要点（`host-agent-rs`）

### 3.1 纯原生传感器采集
- **AMD Zen 1~5 CPU（`amd_pawnio.rs`）**：内嵌签名 `AMDFamily17.bin`，调用本机 `PawnIOLib.dll` 读取 SMN 温度寄存器 `0x00059800`（带 `Global\Access_PCI` 跨进程互斥锁与 `WAIT_ABANDONED` 容错）、RAPL 封装能量 MSR 与逐核 `APERF/MPERF` 真实动态睿频；睡眠唤醒 `dt > 10s` 自动重置能量基准防尖峰。
- **GPU（`amd_adl.rs` / `nvml.rs`）**：优先直调 `atiadlxx.dll` (ADL2) `ADL2_New_QueryPMLogData_Get` 与显存接口，无 AMD 独显时自动回退至 `nvml.dll`。
- **帧率（`etw_fps.rs`）**：通过 Windows 原生实时 ETW 会话仅订阅轻量 `Microsoft-Windows-DXGI`（`Present_Start` 42/55）与 `Microsoft-Windows-D3D9`（`Present_Start` 1），按 `(PID, pSwapChain)` 精确去重并在 2048 帧定长环形缓冲中逐帧统计平均 FPS 与最慢 1% 帧均值（1% Low）；无需安装或注入 RTSS。

### 3.2 图形与 Win32 稳定性设计
- **杜绝显卡 TDR**：浮窗（`desktop_render.rs`）与主控台（`studio_window.rs`）均强制使用 **`D2D1_RENDER_TARGET_TYPE_SOFTWARE`（Direct2D WARP）+ `D2D1_PRESENT_OPTIONS_IMMEDIATELY`**，完全不创建硬件 DXGI 交换链、0 显存占用、不阻塞 VSync，杜绝多层透明窗口与 AMD/NVIDIA 驱动死锁引发的 `LiveKernelEvent 141`。
- **任务栏像素引擎（`taskbar_pixel.rs`）**：采用 32-bit 预乘 BGRA DIB + `UpdateLayeredWindow` 实现逐像素透明与整数像素点阵字形；严格保存并归还 `SelectObject` 旧位图防止 GDI 句柄泄漏；内置 `RenderKey` 脏状态比对减少空载提交；弹出右键菜单期间通过 `in_menu` 暂停 `SetWindowPos` 置顶重入。
- **零重入与异步化**：所有 Win32 窗口回调均遵循“借用 `RefCell` 计算 `WinAction` → 释放借用 → 执行 Win32 副作用”模式；所有 `schtasks` / `ShellExecuteW("runas")` 均在独立后台线程（带 `CoInitializeEx`）执行，UI 线程绝不阻塞。
- **容错与排障**：全局抗毒化互斥锁恢复 + `%LOCALAPPDATA%\CaseSubscreen\crash.log` panic 日志钩子 + `widget.ini` 进程内互斥锁与 `.ini.tmp` 原子替换 + 托盘 `TaskbarCreated` 自动重建。
