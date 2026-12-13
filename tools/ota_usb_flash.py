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
    # Preserve unread replies and incomplete lines for this connection.
    buf = getattr(ser, "_monolith_rx", None)
    if buf is None:
        ser._monolith_rx = buf = bytearray()
    while time.monotonic() < deadline:
        while b"\n" in buf:
            idx = buf.index(b"\n")
            line = buf[:idx].decode("utf-8", errors="replace").strip()
            del buf[: idx + 1]
            if line.startswith(prefixes):
                return line
        if len(buf) > 1024:
            raise ValueError("串口应答过长")
        buf.extend(ser.read(min(ser.in_waiting or 1, 1024)))
    raise TimeoutError(f"等待设备应答 {prefixes} 超时 ({timeout_s:.1f}s)")


SLOTS = ("ota_0", "ota_1")


def check_pong(line: str) -> list[str]:
    fields = [v.strip() for v in line.split(",")]
    if len(fields) < 4 or fields[:3] != ["$PONG", "case-subscreen", "440x1920"] or not fields[3]:
        raise ValueError("设备标识或版本无效")
    return fields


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
        try:
            initial = check_pong(pong)
        except ValueError as exc:
            print(f"[ERROR] 握手失败。{exc}", file=sys.stderr)
            return 2
        print(f"  设备 : {pong}")

        # 2. 启动 OTA 会话
        ser.write(xor_frame(f"OTA_BEGIN,{total},{sha_hex}"))
        ser.flush()
        resp = read_line_matching(ser, ("$OTA_READY,", "$OTA_ERR,"), 8.0)
        if resp.startswith("$OTA_ERR,"):
            print(f"[ERROR] 设备拒绝 OTA: {resp}", file=sys.stderr)
            return 2

        parts = resp.split(",")
        if len(parts) != 3 or not parts[1].isascii() or not parts[1].isdigit() or not 0 < int(parts[1]) <= 4096 or parts[2] not in SLOTS:
            print(f"[ERROR] 无效的 OTA_READY {resp}", file=sys.stderr)
            return 2
        chunk_size, target_slot = int(parts[1]), parts[2]
        if len(initial) > 4 and initial[4] == target_slot:
            print("[ERROR] 目标与正在运行的槽位相同", file=sys.stderr)
            return 2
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
            if ack != f"$OTA_ACK,{end}":
                print(f"\n[ERROR] 偏移不一致: 期望 {end}, 设备回报 {ack}", file=sys.stderr)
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
        if final != f"$OTA_OK,{target_slot}":
            print(f"[ERROR] 写入槽位与预期不一致 {final}", file=sys.stderr)
            return 5
        confirmed_slot = target_slot
        print(f"  镜像已写入 {confirmed_slot}（用时 {dt:.2f}s），等待设备优雅重启并二次验槽...")

    # 5. 重启后自动重连串口发 $PING 复核实际运行槽位，防止静默回滚
    time.sleep(1.8)
    verify_deadline = time.monotonic() + 14.0
    reconnected_pong = None
    while time.monotonic() < verify_deadline:
        try:
            with serial.Serial(args.port, 115200, timeout=0.25, write_timeout=1.0) as ser:
                ser.reset_input_buffer()
                ser.write(b"$PING\n")
                ser.flush()
                reconnected_pong = read_line_matching(ser, ("$PONG,",), 1.5)
                break
        except Exception:
            time.sleep(0.4)

    if not reconnected_pong:
        print(
            f"[WARN] 14s 内未在 {args.port} 收到重启后的 $PONG（可能串口号变化或尚未枚举完成），请在控制中心核对运行槽位。",
            file=sys.stderr,
        )
        return 7

    try:
        p_parts = check_pong(reconnected_pong)
        if len(p_parts) < 5 or p_parts[4] not in SLOTS:
            raise ValueError("缺少有效运行槽位")
    except ValueError as exc:
        print(f"[ERROR] 写入完成，启动未确认。{exc}", file=sys.stderr)
        return 7
    booted_ver, booted_slot = p_parts[3:5]
    if booted_slot != confirmed_slot:
        print(
            f"[ERROR] 检测到 Bootloader 自动回滚！目标槽位 {confirmed_slot}，但重启后仍运行在 {booted_slot} ({booted_ver})！",
            file=sys.stderr,
        )
        return 6

    print(f"✅ USB OTA 升级并二次验槽通过！当前运行: {booted_ver} · {booted_slot}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
