# Windows 轻量硬件监控采集程序（host-agent）

仅负责以极低后台占用采集电脑硬件状态，并通过 USB 串口（默认 1Hz，约 75 字节/秒）推送给 ESP32-P4 副屏；所有 UI 动画与平滑插值均由 ESP32-P4 本地完成。

已在本机（**AMD Ryzen 7 9850X3D + AMD Radeon RX 7800 XT + RTSS**）完成独立 `.venv` 配置与实测验证。

## 传感器数据源（自动择优）

- **AMD Radeon GPU（RX 7800 XT 等）**：原生直调系统驱动 `atiadlxx.dll`（ADL2），零额外软件即可实时读取 **GPU 使用率、核心温度、核心频率、板卡总功耗、显存已用/总量**。
- **NVIDIA GPU**：自动回退 `pynvml`（NVML）。
- **CPU 占用/频率 & 内存**：`psutil`。
- **游戏 FPS & 1% Low**：自动读取后台 `RTSSSharedMemoryV2`（微星小飞机 / RTSS，零额外性能损耗）。
- **CPU 封装温度 & 功耗（Ryzen Tctl / Package Power）**：Windows 读取 CPU 内部温度/功耗需内核驱动，后台开启 **LibreHardwareMonitor**（并启用其 WMI，或在 `.venv` 中安装 `pywin32`）即可自动采集；不开启时其余指标仍全部正常。

## 一键运行

```powershell
cd D:\Project\case-subscreen\host-agent

# 1. 不接设备查看本机真实采集协议帧
.\run_agent.ps1 -DryRun

# 2. 接上副屏丝印 "USB" 口后，推送模拟数据验证端到端动画
.\run_agent.ps1 -Demo

# 3. 正式运行（自动发现副屏 USB 端口、断线自动重连、1Hz 极低占用）
.\run_agent.ps1

# 可选：手动指定端口或 2Hz 采样
.\run_agent.ps1 -Port COM8 -Hz 2
```
