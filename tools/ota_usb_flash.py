# -*- coding: utf-8 -*-
"""
Monolith v3.0 免拔线高速 USB-CDC OTA 升级工具。
直接通过丝印 "USB" 口（TinyUSB CDC，VID 0x303A / PID 0x4001）写入另一 OTA 分区并校验 SHA-256，
完成后自动切换启动槽位并重启（若新固件异常，Bootloader 自动回滚到旧槽位）。
"""
import argparse
import hashlib
import os
import sys
import time
import serial


def xor_frame(body: str) -> bytes:
    x = 0
    for b in body.encode("ascii"):
        x ^= b
    return f"${body}*{x:02X}\n".encode("ascii")


def read_line_matching(ser: serial.Serial, prefixes: tuple[str, ...], timeout_s: float) -> str:
    deadline = time.monotonic() + timeout_s
    buf = bytearray()
    while time.monotonic() < deadline:
        chunk = ser.read(ser.in_waiting or 1)
        if not chunk:
            continue
        buf.extend(chunk)
        while b"\n" in buf:
            idx = buf.index(b"\n")
            line = buf[:idx].decode("utf-8", errors="replace").strip()
            del buf[: idx + 1]
            if any(line.startswith(p) for p in prefixes):
                return line
    raise TimeoutError(f"等待设备应答 {prefixes} 超时 ({timeout_s:.1f}s)")


def main() -> int:
    ap = argparse.ArgumentParser(description="CaseSubscreen USB-CDC High-Speed OTA Flasher")
    ap.add_argument("-p", "--port", required=True, help="目标串口，例如 COM4（右侧 USB 口）")
    ap.add_argument("-f", "--firmware", required=True, help="固件 bin 路径，例如 case_subscreen_monitor.bin")
    args = ap.parse_args()

    if not os.path.isfile(args.firmware):
        print(f"[ERROR] 固件文件不存在: {args.firmware}", file=sys.stderr)
        return 1

    with open(args.firmware, "rb") as fp:
        data = fp.read()
    total = len(data)
    sha_hex = hashlib.sha256(data).hexdigest().upper()

    print(f"=== CaseSubscreen USB-CDC High-Speed OTA ({args.port}) ===")
    print(f"  固件 : {args.firmware}")
    print(f"  大小 : {total:,} bytes ({total / 1024.0:.1f} KiB)")
    print(f"  SHA  : {sha_hex}")

    with serial.Serial(args.port, 115200, timeout=0.2, write_timeout=5.0) as ser:
        ser.reset_input_buffer()
        ser.reset_output_buffer()

        # 1. 握手确认设备支持 v3.0 USB OTA
        ser.write(b"$PING\n")
        ser.flush()
        pong = read_line_matching(ser, ("$PONG,",), 3.0)
        print(f"  设备 : {pong}")

        # 2. 启动 OTA 会话
        ser.write(xor_frame(f"OTA_BEGIN,{total},{sha_hex}"))
        ser.flush()
        resp = read_line_matching(ser, ("$OTA_READY,", "$OTA_ERR,"), 8.0)
        if resp.startswith("$OTA_ERR,"):
            print(f"[ERROR] 设备拒绝 OTA: {resp}", file=sys.stderr)
            return 2

        parts = resp.split(",")
        chunk_size = int(parts[1]) if len(parts) > 1 else 4096
        target_slot = parts[2] if len(parts) > 2 else "ota"
        print(f"  目标 : 分区 {target_slot}（流控块大小 {chunk_size} B）")

        # 3. 逐块高速发送 + 严格流控 ACK
        t0 = time.monotonic()
        sent = 0
        last_print = -1
        while sent < total:
            end = min(sent + chunk_size, total)
            ser.write(data[sent:end])
            ser.flush()
            ack = read_line_matching(ser, ("$OTA_ACK,", "$OTA_ERR,"), 10.0)
            if ack.startswith("$OTA_ERR,"):
                print(f"\n[ERROR] 写入失败: {ack}", file=sys.stderr)
                return 3
            ack_off = int(ack.split(",")[1])
            if ack_off != end:
                print(f"\n[ERROR] 偏移不一致: 期望 {end}, 设备回报 {ack_off}", file=sys.stderr)
                return 4
            sent = end
            pct = int(sent * 100 // total)
            if pct != last_print and (pct % 5 == 0 or pct == 100):
                last_print = pct
                elapsed = max(time.monotonic() - t0, 0.001)
                kbps = (sent / 1024.0) / elapsed
                bar = "=" * (pct // 5) + " " * (20 - pct // 5)
                print(f"\r  [{bar}] {pct:3d}%  {sent / 1024.0:6.1f}/{total / 1024.0:.1f} KiB  ({kbps:.0f} KiB/s)", end="", flush=True)

        # 4. 等待设备完成硬件 SHA-256 校验与切换启动分区
        final = read_line_matching(ser, ("$OTA_OK,", "$OTA_ERR,"), 10.0)
        print()
        if final.startswith("$OTA_ERR,"):
            print(f"[ERROR] 最终校验失败: {final}", file=sys.stderr)
            return 5

        dt = time.monotonic() - t0
        print(f"✅ USB OTA 升级成功！({final}) 用时 {dt:.2f}s，设备正在自动重启...")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
