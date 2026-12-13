#!/usr/bin/env python3
"""
Monolith OS — Single-Source-of-Truth LVGL 9 Font Generator.

Regenerates firmware/main/ui/fonts/font_monolith_{144,96,44}.c from Windows system
TrueType fonts via `npx lv_font_conv`, with:
  1. Complete instrument glyph ranges (digits, `:`, `.`, `-`, `+`, `%`, `/`, `°`,
     space, and required uppercase letters) using pure hex `--range` specs to
     avoid any Windows shell quoting/encoding pitfalls.
  2. Native LVGL 9 `.fallback` chain (`lv_font_montserrat_48` / `36`) so even an
     unexpected ASCII glyph never renders as a blank/tofu box on the physical LCD.

Usage:
    python firmware/tools/gen_fonts.py
"""

from __future__ import annotations

import pathlib
import shutil
import subprocess
import sys

REPO_ROOT = pathlib.Path(__file__).resolve().parents[2]
FONTS_OUT_DIR = REPO_ROOT / "firmware" / "main" / "ui" / "fonts"

FONT_SPECS = [
    {
        "name": "font_monolith_144",
        "ttf": r"C:\Windows\Fonts\segoeuil.ttf",
        "size": 144,
        "bpp": 4,
        # Space, %, +, -, ., 0-9, :, F, O, ° (omit '/' to preserve tight baseline metrics)
        "range": "0x20,0x25,0x2B,0x2D-0x2E,0x30-0x3A,0x46,0x4F,0xB0",
        "fallback": "lv_font_montserrat_48",
    },
    {
        "name": "font_monolith_96",
        "ttf": r"C:\Windows\Fonts\segoeuil.ttf",
        "size": 96,
        "bpp": 4,
        # Space, %, +, -, ., 0-9, :, C, F, G, O, W, ° (omit '/' to preserve tight baseline metrics)
        "range": "0x20,0x25,0x2B,0x2D-0x2E,0x30-0x3A,0x43,0x46,0x47,0x4F,0x57,0xB0",
        "fallback": "lv_font_montserrat_48",
    },
    {
        "name": "font_monolith_44",
        "ttf": r"C:\Windows\Fonts\bahnschrift.ttf",
        "size": 44,
        "bpp": 4,
        # Space, %, +, -./0-9:, A-Z, °
        "range": "0x20,0x25,0x2B,0x2D-0x3A,0x41-0x5A,0xB0",
        "fallback": "lv_font_montserrat_36",
    },
    # Full-ASCII + ° + • crisp UI typography suite (replaces chubby built-in Montserrat)
    {
        "name": "font_monolith_28",
        "ttf": r"C:\Windows\Fonts\bahnschrift.ttf",
        "size": 28,
        "bpp": 4,
        "range": "0x20-0x7E,0xB0,0x2022",
        "fallback": "lv_font_montserrat_28",
    },
    {
        "name": "font_monolith_24",
        "ttf": r"C:\Windows\Fonts\segoeui.ttf",
        "size": 24,
        "bpp": 4,
        "range": "0x20-0x7E,0xB0,0x2022",
        "fallback": "lv_font_montserrat_24",
    },
    {
        "name": "font_monolith_20",
        "ttf": r"C:\Windows\Fonts\seguisb.ttf",
        "size": 20,
        "bpp": 4,
        "range": "0x20-0x7E,0xB0,0x2022",
        "fallback": "lv_font_montserrat_20",
    },
    {
        "name": "font_monolith_16",
        "ttf": r"C:\Windows\Fonts\segoeui.ttf",
        "size": 16,
        "bpp": 4,
        "range": "0x20-0x7E,0xB0,0x2022",
        "fallback": "lv_font_montserrat_16",
    },
    {
        "name": "font_monolith_14",
        "ttf": r"C:\Windows\Fonts\bahnschrift.ttf",
        "size": 14,
        "bpp": 4,
        "range": "0x20-0x7E,0xB0,0x2022",
        "fallback": "lv_font_montserrat_14",
    },
]


def find_npx() -> str:
    for candidate in ("npx.cmd", "npx"):
        found = shutil.which(candidate)
        if found:
            return found
    raise RuntimeError("npx not found on PATH; please install Node.js to run lv_font_conv.")


def main() -> int:
    npx = find_npx()
    FONTS_OUT_DIR.mkdir(parents=True, exist_ok=True)

    for spec in FONT_SPECS:
        ttf = pathlib.Path(spec["ttf"])
        if not ttf.exists():
            print(f"[ERROR] Source font not found: {ttf}", file=sys.stderr)
            return 1

        out_path = FONTS_OUT_DIR / f"{spec['name']}.c"
        cmd = [
            npx,
            "--yes",
            "lv_font_conv",
            "--font", str(ttf),
            "--size", str(spec["size"]),
            "--bpp", str(spec["bpp"]),
            "--format", "lvgl",
            "--lv-include", "lvgl.h",
            "--lv-font-name", spec["name"],
            "--lv-fallback", spec["fallback"],
            "--range", spec["range"],
            "--no-compress",
            "-o", str(out_path),
        ]
        print(f"[GEN] {spec['name']} ({spec['size']}px, fallback={spec['fallback']}) ...")
        res = subprocess.run(cmd, check=False)
        if res.returncode != 0:
            print(f"[ERROR] lv_font_conv failed for {spec['name']} (exit {res.returncode})", file=sys.stderr)
            return res.returncode

        kb = out_path.stat().st_size / 1024.0
        print(f"      -> {out_path.name} ({kb:.1f} KiB)")

    print("[DONE] All Monolith LVGL fonts regenerated.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
