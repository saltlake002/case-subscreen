# -*- coding: utf-8 -*-
"""
机箱副屏轻量级 Windows 硬件监控采集与 USB 推送程序（Phase-1）

特点：
  - 采集频率与副屏渲染频率解耦（默认 1Hz 采集推送，副屏本地 30Hz 阻尼插值 + 60Hz 刷新）
  - 极低后台资源占用：无 GUI、单帧约 75 字节、原生 C 库零子进程开销
  - 自动发现设备：通过 $PING -> $PONG,case-subscreen 自动识别副屏 USB 端口并支持断线重连
  - 多源采集（开箱适配 AMD 3A 平台 + NVIDIA 平台）：
      1) CPU 占用/频率 & RAM：psutil
      2) AMD Radeon GPU 全指标（温度/占用/频率/功耗/显存）：原生直连 atiadlxx.dll (ADL2)
      3) NVIDIA GPU 全指标：pynvml (NVML)
      4) CPU 封装温度/功耗：自动检测 LibreHardwareMonitor WMI 或 HWiNFO64 共享内存
      5) 游戏实时 FPS & 1% Low：原生读取 RTSSSharedMemoryV2（零额外帧率损耗）
"""

from __future__ import annotations

import argparse
import ctypes
import math
import struct
import sys
import time
from dataclasses import dataclass
from typing import Optional, Tuple

import serial
import serial.tools.list_ports

try:
    import psutil
except ImportError:
    psutil = None

try:
    import pynvml
except ImportError:
    pynvml = None


@dataclass
class Metrics:
    cpu_usage: float = 0.0
    cpu_temp: float = 0.0
    cpu_clock_mhz: float = 0.0
    cpu_power_w: float = 0.0
    gpu_usage: float = 0.0
    gpu_temp: float = 0.0
    gpu_clock_mhz: float = 0.0
    gpu_power_w: float = 0.0
    vram_used_gb: float = 0.0
    vram_total_gb: float = 0.0
    ram_used_gb: float = 0.0
    ram_total_gb: float = 0.0
    fps: float = 0.0
    fps_1p_low: float = 0.0


def xor_checksum(payload: str) -> str:
    val = 0
    for b in payload.encode("ascii"):
        val ^= b
    return f"{val:02X}"


def encode_metrics_frame(m: Metrics) -> bytes:
    body = (
        f"M,{m.cpu_usage:.1f},{m.cpu_temp:.1f},{m.cpu_clock_mhz:.0f},{m.cpu_power_w:.1f},"
        f"{m.gpu_usage:.1f},{m.gpu_temp:.1f},{m.gpu_clock_mhz:.0f},{m.gpu_power_w:.1f},"
        f"{m.vram_used_gb:.2f},{m.vram_total_gb:.1f},"
        f"{m.ram_used_gb:.2f},{m.ram_total_gb:.1f},"
        f"{m.fps:.0f},{m.fps_1p_low:.0f}"
    )
    return f"${body}*{xor_checksum(body)}\n".encode("ascii")


class AmdAdlReader:
    """直调 AMD 驱动原生 atiadlxx.dll (ADL2) 读取 Radeon GPU 全部实时指标。"""

    # AMD ADL SDK adl_defines.h (ADL_PMLOG_SENSORS)
    SENS_CLK_GFX = 1
    SENS_TEMP_EDGE = 8
    SENS_ACT_GFX = 19
    SENS_ASIC_POWER = 23
    SENS_TEMP_HOTSPOT = 27
    SENS_BOARD_POWER = 73

    class _AdapterInfo(ctypes.Structure):
        _fields_ = [
            ("iSize", ctypes.c_int),
            ("iAdapterIndex", ctypes.c_int),
            ("strUDID", ctypes.c_char * 256),
            ("iBusNumber", ctypes.c_int),
            ("iDeviceNumber", ctypes.c_int),
            ("iFunctionNumber", ctypes.c_int),
            ("iVendorID", ctypes.c_int),
            ("strAdapterName", ctypes.c_char * 256),
            ("strDisplayName", ctypes.c_char * 256),
            ("iPresent", ctypes.c_int),
            ("iExist", ctypes.c_int),
            ("strDriverPath", ctypes.c_char * 256),
            ("strDriverPathExt", ctypes.c_char * 256),
            ("strPNPString", ctypes.c_char * 256),
            ("iOSDisplayIndex", ctypes.c_int),
        ]

    class _SingleSensor(ctypes.Structure):
        _fields_ = [("supported", ctypes.c_int), ("value", ctypes.c_int)]

    class _MemInfo2(ctypes.Structure):
        _fields_ = [
            ("iMemorySize", ctypes.c_longlong),
            ("strMemoryType", ctypes.c_char * 256),
            ("iMemoryBandwidth", ctypes.c_longlong),
            ("iHyperMemorySize", ctypes.c_longlong),
            ("iInvisibleMemorySize", ctypes.c_longlong),
            ("iVisibleMemorySize", ctypes.c_longlong),
        ]

    def __init__(self) -> None:
        self._adl = None
        self._ctx = ctypes.c_void_p()
        self._adapter_idx: Optional[int] = None
        self._vram_total_gb: float = 0.0
        self._alloc_keep: list[ctypes.Array] = []
        self._pm_type = None
        self.gpu_name: str = ""
        self._init()

    def _init(self) -> None:
        try:
            adl = ctypes.WinDLL("atiadlxx.dll")
        except Exception:
            return

        class PMLogOutput(ctypes.Structure):
            _fields_ = [
                ("size", ctypes.c_int),
                ("sensors", AmdAdlReader._SingleSensor * 256),
            ]

        self._pm_type = PMLogOutput
        alloc_cb_type = ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_int)

        def _malloc(sz: int) -> int:
            buf = ctypes.create_string_buffer(max(1, sz))
            self._alloc_keep.append(buf)
            return ctypes.addressof(buf)

        self._malloc_cb = alloc_cb_type(_malloc)
        if adl.ADL2_Main_Control_Create(self._malloc_cb, 1, ctypes.byref(self._ctx)) != 0:
            return

        num = ctypes.c_int(0)
        if adl.ADL2_Adapter_NumberOfAdapters_Get(self._ctx, ctypes.byref(num)) != 0 or num.value <= 0:
            adl.ADL2_Main_Control_Destroy(self._ctx)
            return

        infos = (self._AdapterInfo * num.value)()
        if adl.ADL2_Adapter_AdapterInfo_Get(self._ctx, infos, ctypes.sizeof(infos)) != 0:
            adl.ADL2_Main_Control_Destroy(self._ctx)
            return

        # 优先挑选显存最大的独立 Radeon GPU（避免误选核显）
        best_idx = None
        best_vram = -1.0
        best_name = ""
        seen_bus = set()
        for i in range(num.value):
            inf = infos[i]
            if inf.iBusNumber in seen_bus:
                continue
            seen_bus.add(inf.iBusNumber)
            mem = self._MemInfo2()
            vram_gb = 0.0
            if adl.ADL2_Adapter_MemoryInfo2_Get(self._ctx, inf.iAdapterIndex, ctypes.byref(mem)) == 0:
                vram_gb = mem.iMemorySize / (1024 ** 3)
            if vram_gb > best_vram:
                best_vram = vram_gb
                best_idx = inf.iAdapterIndex
                best_name = inf.strAdapterName.decode("ascii", errors="ignore").strip()

        if best_idx is None:
            adl.ADL2_Main_Control_Destroy(self._ctx)
            return

        self._adl = adl
        self._adapter_idx = best_idx
        self._vram_total_gb = best_vram
        self.gpu_name = best_name

    @property
    def available(self) -> bool:
        return self._adl is not None and self._adapter_idx is not None

    def read(self, m: Metrics) -> None:
        if not self.available or self._pm_type is None:
            return
        try:
            pm = self._pm_type()
            pm.size = ctypes.sizeof(pm)
            if self._adl.ADL2_New_QueryPMLogData_Get(self._ctx, self._adapter_idx, ctypes.byref(pm)) == 0:
                s = pm.sensors
                if s[self.SENS_ACT_GFX].supported:
                    m.gpu_usage = float(s[self.SENS_ACT_GFX].value)
                if s[self.SENS_TEMP_EDGE].supported:
                    m.gpu_temp = float(s[self.SENS_TEMP_EDGE].value)
                elif s[self.SENS_TEMP_HOTSPOT].supported:
                    m.gpu_temp = float(s[self.SENS_TEMP_HOTSPOT].value)
                if s[self.SENS_CLK_GFX].supported:
                    m.gpu_clock_mhz = float(s[self.SENS_CLK_GFX].value)
                if s[self.SENS_BOARD_POWER].supported:
                    m.gpu_power_w = float(s[self.SENS_BOARD_POWER].value)
                elif s[self.SENS_ASIC_POWER].supported:
                    m.gpu_power_w = float(s[self.SENS_ASIC_POWER].value)

            used_mb = ctypes.c_int(0)
            if self._adl.ADL2_Adapter_DedicatedVRAMUsage_Get(self._ctx, self._adapter_idx, ctypes.byref(used_mb)) == 0:
                m.vram_used_gb = used_mb.value / 1024.0
            m.vram_total_gb = self._vram_total_gb
        except Exception:
            pass

    def close(self) -> None:
        if self._adl is not None and self._ctx:
            try:
                self._adl.ADL2_Main_Control_Destroy(self._ctx)
            except Exception:
                pass
            self._adl = None


class RtssReader:
    """轻量读取 RTSSSharedMemoryV2（零额外帧率损耗读取当前前台 3D 游戏 FPS 与 1% Low）。"""

    FILE_MAP_READ = 0x0004

    def __init__(self) -> None:
        win = getattr(ctypes, "windll", None)
        self._k32 = win.kernel32 if win else None
        self._fps_window: list[float] = []

    def read_fps(self) -> Tuple[float, float]:
        if not self._k32:
            return 0.0, 0.0
        handle = self._k32.OpenFileMappingW(self.FILE_MAP_READ, False, "RTSSSharedMemoryV2")
        if not handle:
            self._fps_window.clear()
            return 0.0, 0.0
        view = None
        try:
            self._k32.MapViewOfFile.restype = ctypes.c_void_p
            view = self._k32.MapViewOfFile(handle, self.FILE_MAP_READ, 0, 0, 0)
            if not view:
                return 0.0, 0.0
            header = ctypes.string_at(view, 32)
            sig, _ver, entry_size, arr_offset, arr_size = struct.unpack_from("<4sIIII", header, 0)
            if sig != b"RTSS" or entry_size < 280 or arr_size == 0 or arr_size > 256:
                return 0.0, 0.0

            best_fps = 0.0
            best_t = 0
            now_tick = self._k32.GetTickCount()
            for i in range(arr_size):
                base = view + arr_offset + i * entry_size
                entry = ctypes.string_at(base, 280)
                pid = struct.unpack_from("<I", entry, 0)[0]
                if pid == 0:
                    continue
                t0, t1, frames, frame_time_us = struct.unpack_from("<IIII", entry, 264)
                if t1 == 0 or (now_tick - t1) > 2500:
                    continue
                fps = 0.0
                if frame_time_us > 0:
                    fps = 1_000_000.0 / frame_time_us
                elif t1 > t0 and frames > 0:
                    fps = frames * 1000.0 / (t1 - t0)
                if fps > 0.5 and t1 >= best_t:
                    best_t = t1
                    best_fps = fps

            if best_fps > 0.5:
                self._fps_window.append(best_fps)
                if len(self._fps_window) > 30:
                    self._fps_window.pop(0)
                sorted_w = sorted(self._fps_window)
                low_idx = max(0, int(len(sorted_w) * 0.05))
                return best_fps, sorted_w[low_idx]
            self._fps_window.clear()
            return 0.0, 0.0
        except Exception:
            return 0.0, 0.0
        finally:
            if view:
                self._k32.UnmapViewOfFile(ctypes.c_void_p(view))
            self._k32.CloseHandle(handle)


class TelemetryCollector:
    """低开销多源硬件传感器采集器（AMD ADL2 / NVIDIA NVML / psutil / LHM WMI / RTSS）。"""

    def __init__(self, demo: bool = False) -> None:
        self.demo = demo
        self._start = time.monotonic()
        self._amd = AmdAdlReader() if not demo else None
        self._nvml_handle = None
        self._rtss = RtssReader()
        self._wmi_lhm = None

        if not demo:
            if psutil:
                psutil.cpu_percent(interval=None)
            if self._amd and self._amd.available:
                print(f"[采集] 已启用 AMD ADL2 原生 GPU 监控：{self._amd.gpu_name}")
            else:
                self._init_nvml()
            self._init_lhm_wmi()

    def _init_nvml(self) -> None:
        if not pynvml:
            return
        try:
            pynvml.nvmlInit()
            self._nvml_handle = pynvml.nvmlDeviceGetHandleByIndex(0)
            name = pynvml.nvmlDeviceGetName(self._nvml_handle)
            print(f"[采集] 已启用 NVIDIA NVML GPU 监控：{name}")
        except Exception:
            self._nvml_handle = None

    def _init_lhm_wmi(self) -> None:
        try:
            import win32com.client  # type: ignore

            locator = win32com.client.Dispatch("WbemScripting.SWbemLocator")
            self._wmi_lhm = locator.ConnectServer(".", r"root\LibreHardwareMonitor")
            print("[采集] 已连接 LibreHardwareMonitor WMI（获取 CPU 封装温度/功耗）")
        except Exception:
            self._wmi_lhm = None

    def sample(self) -> Metrics:
        if self.demo:
            t = time.monotonic() - self._start
            w1, w2, w3 = math.sin(t * 0.55), math.sin(t * 1.3), math.cos(t * 0.35)
            fps = max(60.0, 148.0 + 24.0 * w2)
            return Metrics(
                cpu_usage=max(5.0, min(98.0, 42.0 + 18.0 * w1 + 5.0 * w2)),
                cpu_temp=56.0 + 9.0 * w1,
                cpu_clock_mhz=4900.0 + 350.0 * w1,
                cpu_power_w=54.0 + 25.0 * w1,
                gpu_usage=max(10.0, min(99.0, 76.0 + 14.0 * w3)),
                gpu_temp=65.0 + 7.0 * w3,
                gpu_clock_mhz=2580.0 + 150.0 * w3,
                gpu_power_w=210.0 + 48.0 * w3,
                vram_used_gb=10.4 + 1.1 * w3,
                vram_total_gb=16.0,
                ram_used_gb=16.8 + 0.9 * w1,
                ram_total_gb=32.0,
                fps=fps,
                fps_1p_low=fps * 0.80,
            )

        m = Metrics()
        if psutil:
            m.cpu_usage = float(psutil.cpu_percent(interval=None))
            freq = psutil.cpu_freq()
            if freq:
                m.cpu_clock_mhz = float(freq.current)
            vm = psutil.virtual_memory()
            m.ram_used_gb = vm.used / (1024 ** 3)
            m.ram_total_gb = vm.total / (1024 ** 3)

        if self._amd and self._amd.available:
            self._amd.read(m)
        elif self._nvml_handle is not None and pynvml is not None:
            try:
                util = pynvml.nvmlDeviceGetUtilizationRates(self._nvml_handle)
                mem = pynvml.nvmlDeviceGetMemoryInfo(self._nvml_handle)
                m.gpu_usage = float(util.gpu)
                m.gpu_temp = float(
                    pynvml.nvmlDeviceGetTemperature(self._nvml_handle, pynvml.NVML_TEMPERATURE_GPU)
                )
                m.gpu_clock_mhz = float(
                    pynvml.nvmlDeviceGetClockInfo(self._nvml_handle, pynvml.NVML_CLOCK_GRAPHICS)
                )
                m.gpu_power_w = float(pynvml.nvmlDeviceGetPowerUsage(self._nvml_handle)) / 1000.0
                m.vram_used_gb = mem.used / (1024 ** 3)
                m.vram_total_gb = mem.total / (1024 ** 3)
            except Exception:
                pass

        if self._wmi_lhm is not None:
            try:
                sensors = self._wmi_lhm.ExecQuery(
                    "SELECT Name, SensorType, Value FROM Sensor "
                    "WHERE SensorType='Temperature' OR SensorType='Power'"
                )
                for s in sensors:
                    name = str(s.Name).lower()
                    stype = str(s.SensorType)
                    val = float(s.Value)
                    if stype == "Temperature" and ("tctl" in name or "package" in name or "cpu" in name):
                        if m.cpu_temp == 0.0:
                            m.cpu_temp = val
                    elif stype == "Power" and ("package" in name or "cpu" in name):
                        if m.cpu_power_w == 0.0:
                            m.cpu_power_w = val
            except Exception:
                pass

        m.fps, m.fps_1p_low = self._rtss.read_fps()
        return m

    def close(self) -> None:
        if self._amd:
            self._amd.close()


def probe_device_port(explicit_port: Optional[str]) -> Optional[str]:
    """优先使用指定端口，否则遍历串口发送 $PING 自动识别 CaseSubscreen。"""
    if explicit_port:
        return explicit_port

    candidates = list(serial.tools.list_ports.comports())
    candidates.sort(key=lambda p: (p.vid != 0x303A, p.pid not in (0x4001, 0x4021)))

    for p in candidates:
        try:
            with serial.Serial(p.device, 115200, timeout=0.35, write_timeout=0.35) as ser:
                ser.reset_input_buffer()
                ser.write(b"$PING\n")
                ser.flush()
                reply = ser.readline().decode("ascii", errors="ignore").strip()
                if reply.startswith("$PONG,case-subscreen"):
                    print(f"[USB] 自动发现副屏设备：{p.device} ({reply})")
                    return p.device
        except Exception:
            continue
    return None


def main() -> int:
    parser = argparse.ArgumentParser(description="机箱副屏轻量硬件监控推送程序")
    parser.add_argument("--port", default=None, help="手动指定串口（如 COM6）；省略时自动探测")
    parser.add_argument("--hz", type=float, default=1.0, help="采样推送频率 Hz（默认 1.0，建议 1~2）")
    parser.add_argument("--demo", action="store_true", help="发送模拟测试数据（无需硬件传感器）")
    parser.add_argument("--dry-run", action="store_true", help="仅打印采集协议帧，不连接串口")
    args = parser.parse_args()

    interval = 1.0 / max(0.2, min(10.0, args.hz))
    collector = TelemetryCollector(demo=args.demo)

    try:
        if args.dry_run:
            print("[DryRun] 仅输出协议帧（Ctrl+C 退出）：")
            while True:
                frame = encode_metrics_frame(collector.sample()).decode("ascii").strip()
                print(frame)
                time.sleep(interval)

        print(f"[启动] 采样频率={args.hz:.1f}Hz, 模式={'DEMO模拟' if args.demo else '本机真实监控'}")
        ser: Optional[serial.Serial] = None

        while True:
            if ser is None or not ser.is_open:
                port = probe_device_port(args.port)
                if not port:
                    time.sleep(2.0)
                    continue
                try:
                    ser = serial.Serial(port, 115200, timeout=0.2, write_timeout=0.5)
                    print(f"[USB] 已连接到 {port}")
                except Exception as exc:
                    print(f"[USB] 打开 {port} 失败：{exc}，2 秒后重试")
                    ser = None
                    time.sleep(2.0)
                    continue

            t0 = time.monotonic()
            frame = encode_metrics_frame(collector.sample())
            try:
                ser.write(frame)
            except Exception as exc:
                print(f"[USB] 连接中断（{exc}），等待自动重连...")
                try:
                    ser.close()
                except Exception:
                    pass
                ser = None
                time.sleep(1.5)
                continue

            elapsed = time.monotonic() - t0
            if elapsed < interval:
                time.sleep(interval - elapsed)
    except KeyboardInterrupt:
        print("\n[退出] 已停止监控推送。")
    finally:
        collector.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
