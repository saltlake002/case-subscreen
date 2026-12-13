#!/usr/bin/env python3
"""
Monolith OS — Compile-Time LVGL Glyph Coverage Auditor.

Parses actual LVGL font cmaps directly from:
  - firmware/main/ui/fonts/font_monolith_*.c
  - firmware/managed_components/lvgl__lvgl/src/font/lv_font_montserrat_14.c

Then scans every firmware/main/ui/*.c source file to verify that:
  1. Every string literal (and snprintf format literal) rendered into any
     `font_monolith_*` label uses ONLY characters natively present in that
     primary font (never silently relying on fallback or producing tofu boxes).
  2. Every string literal rendered into any `lv_font_montserrat_*` label
     (excluding ESP_LOG* / comments) uses ONLY codepoints supported by LVGL's
     built-in Montserrat font (e.g. catches U+00B7 '·' vs supported U+2022 '•').

Exit code 0 = all glyphs covered; non-zero = missing glyph(s) detected.
"""

from __future__ import annotations

import pathlib
import re
import sys
from typing import Dict, List, Set, Tuple

REPO_ROOT = pathlib.Path(__file__).resolve().parents[2]
UI_DIR = REPO_ROOT / "firmware" / "main" / "ui"
FONTS_DIR = UI_DIR / "fonts"
MONTSERRAT_REF = (
    REPO_ROOT
    / "firmware"
    / "managed_components"
    / "lvgl__lvgl"
    / "src"
    / "font"
    / "lv_font_montserrat_14.c"
)


def parse_c_int_array(src: str, array_name: str) -> List[int]:
    m = re.search(rf"{re.escape(array_name)}\s*\[\s*\]\s*=\s*\{{([^}}]*)\}}", src, re.S)
    if not m:
        return []
    return [int(tok.strip(), 0) for tok in m.group(1).split(",") if tok.strip()]


def parse_lvgl_font_codepoints(font_c_path: pathlib.Path) -> Set[int]:
    """Parse LVGL lv_font_fmt_txt_cmap_t entries from a generated LVGL font .c file."""
    src = font_c_path.read_text(encoding="utf-8", errors="ignore")
    cmaps_m = re.search(r"cmaps\s*\[\s*\]\s*=\s*\{(.*?)\n\};", src, re.S)
    if not cmaps_m:
        raise ValueError(f"Could not locate cmaps[] in {font_c_path}")

    cps: Set[int] = set()
    block = cmaps_m.group(1)
    for entry in re.finditer(r"\{([^{}]+)\}", block, re.S):
        body = entry.group(1)
        rs = re.search(r"\.range_start\s*=\s*(\d+)", body)
        rl = re.search(r"\.range_length\s*=\s*(\d+)", body)
        ul = re.search(r"\.unicode_list\s*=\s*(\w+)", body)
        gl = re.search(r"\.glyph_id_ofs_list\s*=\s*(\w+)", body)
        tp = re.search(r"\.type\s*=\s*(\w+)", body)
        if not (rs and rl and tp):
            continue

        range_start = int(rs.group(1))
        range_length = int(rl.group(1))
        cmap_type = tp.group(1)

        if cmap_type == "LV_FONT_FMT_TXT_CMAP_FORMAT0_TINY":
            for cp in range(range_start, range_start + range_length):
                cps.add(cp)
        elif cmap_type == "LV_FONT_FMT_TXT_CMAP_FORMAT0_FULL":
            ofs_name = gl.group(1) if gl else "NULL"
            if ofs_name == "NULL":
                for cp in range(range_start, range_start + range_length):
                    cps.add(cp)
            else:
                ofs_list = parse_c_int_array(src, ofs_name)
                for i, ofs in enumerate(ofs_list):
                    if ofs != 0:
                        cps.add(range_start + i)
        elif cmap_type in (
            "LV_FONT_FMT_TXT_CMAP_SPARSE_TINY",
            "LV_FONT_FMT_TXT_CMAP_SPARSE_FULL",
        ):
            ul_name = ul.group(1) if ul else "NULL"
            if ul_name != "NULL":
                for delta in parse_c_int_array(src, ul_name):
                    cps.add(range_start + delta)

    return cps


def strip_c_comments(src: str) -> str:
    """Remove // and /* */ comments while preserving line count and string literals."""
    out: List[str] = []
    i = 0
    n = len(src)
    while i < n:
        ch = src[i]
        if ch == '"':
            out.append(ch)
            i += 1
            while i < n:
                c = src[i]
                out.append(c)
                i += 1
                if c == "\\" and i < n:
                    out.append(src[i])
                    i += 1
                elif c == '"':
                    break
        elif ch == "/" and i + 1 < n and src[i + 1] == "/":
            while i < n and src[i] != "\n":
                i += 1
        elif ch == "/" and i + 1 < n and src[i + 1] == "*":
            i += 2
            while i + 1 < n and not (src[i] == "*" and src[i + 1] == "/"):
                if src[i] == "\n":
                    out.append("\n")
                i += 1
            i += 2
        else:
            out.append(ch)
            i += 1
    return "".join(out)


def decode_c_string(raw: str) -> str:
    """Decode common C escape sequences inside a C string literal."""
    def repl(m: re.Match[str]) -> str:
        esc = m.group(1)
        simple = {"n": "\n", "r": "\r", "t": "\t", '"': '"', "\\": "\\"}
        if esc in simple:
            return simple[esc]
        return ""

    return re.sub(r"\\([nrt\"\\])", repl, raw)


def extract_literal_chars_from_printf_fmt(fmt: str) -> str:
    """Return literal characters from a printf format string (converting %% -> %)."""
    out: List[str] = []
    i = 0
    n = len(fmt)
    while i < n:
        if fmt[i] == "%":
            if i + 1 < n and fmt[i + 1] == "%":
                out.append("%")
                i += 2
                continue
            # Skip flags, width, precision, length, conversion specifier
            m = re.match(r"%[-+ #0]*(\d+|\*)?(\.(\d+|\*))?(hh|h|ll|l|z|t|j)?[diuoxXfFeEgGaAcspn]", fmt[i:])
            if m:
                i += len(m.group(0))
                continue
        out.append(fmt[i])
        i += 1
    return "".join(out)


def check_text(
    text: str,
    font_name: str,
    font_cps: Set[int],
    file_name: str,
    line_no: int,
    errors: List[str],
) -> None:
    seen_missing: Set[int] = set()
    for ch in text:
        cp = ord(ch)
        if ch in ("\n", "\r", "\t"):
            continue
        if cp not in font_cps and cp not in seen_missing:
            seen_missing.add(cp)
            errors.append(
                f"{file_name}:{line_no}: font `{font_name}` missing glyph "
                f"'{ch}' (U+{cp:04X}) in \"{text}\""
            )


def audit() -> int:
    font_map: Dict[str, Set[int]] = {}
    for fc in sorted(FONTS_DIR.glob("font_monolith_*.c")):
        font_map[fc.stem] = parse_lvgl_font_codepoints(fc)

    if MONTSERRAT_REF.exists():
        montserrat_cps = parse_lvgl_font_codepoints(MONTSERRAT_REF)
    else:
        # Fallback if managed_components hasn't been fetched yet: ASCII + ° + •
        montserrat_cps = set(range(32, 127)) | {0x00B0, 0x2022}

    errors: List[str] = []
    checked_labels = 0
    checked_strings = 0

    create_re = re.compile(
        r"(?:(?P<var>[A-Za-z_][A-Za-z0-9_.\->\[\]]*)\s*=\s*)?"
        r"ui_create_label\s*\([^,]+,\s*\"(?P<text>(?:\\.|[^\"\\])*)\"\s*,\s*&(?P<font>[A-Za-z0-9_]+)"
    )
    set_font_re = re.compile(
        r"lv_obj_set_style_text_font\s*\(\s*(?P<var>[A-Za-z_][A-Za-z0-9_.\->\[\]]*)\s*,\s*&(?P<font>[A-Za-z0-9_]+)"
    )
    set_text_lit_re = re.compile(
        r"(?:ui_label_set_text_if_changed|lv_label_set_text(?:_static)?)\s*\(\s*"
        r"(?P<var>[A-Za-z_][A-Za-z0-9_.\->\[\]]*)\s*,\s*\"(?P<text>(?:\\.|[^\"\\])*)\""
    )
    set_text_var_re = re.compile(
        r"(?:ui_label_set_text_if_changed|lv_label_set_text)\s*\(\s*"
        r"(?P<var>[A-Za-z_][A-Za-z0-9_.\->\[\]]*)\s*,\s*(?P<buf>[A-Za-z_][A-Za-z0-9_]*)\s*\)"
    )
    snprintf_re = re.compile(
        r"(?:snprintf|TEL_FORMAT)\s*\(\s*(?P<buf>[A-Za-z_][A-Za-z0-9_]*)\s*,[^,]+,(?:\s*TEL_[A-Z0-9_ |]+,)?\s*\"(?P<fmt>(?:\\.|[^\"\\])*)\""
    )
    any_str_re = re.compile(r"\"((?:\\.|[^\"\\])*)\"")

    for src_path in sorted(UI_DIR.rglob("*.c")):
        if FONTS_DIR in src_path.parents:
            continue
        clean = strip_c_comments(src_path.read_text(encoding="utf-8"))
        lines = clean.splitlines()

        # Pass 1: collect label variable -> font mapping and check initial texts
        var_to_font: Dict[str, str] = {}
        for lineno, line in enumerate(lines, 1):
            for m in create_re.finditer(line):
                var = m.group("var")
                font = m.group("font")
                text = decode_c_string(m.group("text"))
                if var:
                    var_to_font[var] = font
                checked_labels += 1
                checked_strings += 1
                if font in font_map:
                    check_text(text, font, font_map[font], src_path.name, lineno, errors)
                elif font.startswith("lv_font_montserrat_"):
                    check_text(text, font, montserrat_cps, src_path.name, lineno, errors)

            for m in set_font_re.finditer(line):
                var_to_font[m.group("var")] = m.group("font")

        # Pass 2: check direct set_text literals and snprintf->set_text chains
        last_snprintf_fmt: Dict[str, Tuple[int, str]] = {}
        for lineno, line in enumerate(lines, 1):
            for m in snprintf_re.finditer(line):
                fmt = decode_c_string(m.group("fmt"))
                if m.group(0).startswith("TEL_FORMAT"):
                    fmt += "--"  # missing-data branch must also have glyph coverage
                last_snprintf_fmt[m.group("buf")] = (lineno, fmt)

            for m in set_text_lit_re.finditer(line):
                var = m.group("var")
                font = var_to_font.get(var)
                if not font:
                    continue
                text = decode_c_string(m.group("text"))
                checked_strings += 1
                if font in font_map:
                    check_text(text, font, font_map[font], src_path.name, lineno, errors)
                elif font.startswith("lv_font_montserrat_"):
                    check_text(text, font, montserrat_cps, src_path.name, lineno, errors)

            for m in set_text_var_re.finditer(line):
                var = m.group("var")
                buf = m.group("buf")
                font = var_to_font.get(var)
                if not font or buf not in last_snprintf_fmt:
                    continue
                fmt_line, fmt_str = last_snprintf_fmt[buf]
                if lineno - fmt_line <= 10:
                    lit = extract_literal_chars_from_printf_fmt(fmt_str)
                    checked_strings += 1
                    if font in font_map:
                        check_text(lit, font, font_map[font], src_path.name, fmt_line, errors)
                    elif font.startswith("lv_font_montserrat_"):
                        check_text(lit, font, montserrat_cps, src_path.name, fmt_line, errors)

            # Pass 3: guard ALL non-log UI strings against non-ASCII unsupported by Montserrat
            stripped = line.lstrip()
            if stripped.startswith(("ESP_LOG", "ESP_RETURN_ON", "ESP_GOTO_ON", "#include")):
                continue
            for sm in any_str_re.finditer(line):
                s = decode_c_string(sm.group(1))
                for ch in s:
                    if ord(ch) > 127 and ord(ch) not in montserrat_cps:
                        errors.append(
                            f"{src_path.name}:{lineno}: non-ASCII glyph '{ch}' (U+{ord(ch):04X}) "
                            f"is NOT in built-in LVGL Montserrat font: \"{s}\""
                        )

    if errors:
        print(f"[GLYPH AUDIT FAILED] {len(errors)} missing glyph issue(s):", file=sys.stderr)
        for e in errors:
            print(f"  - {e}", file=sys.stderr)
        return 1

    # Also guard UI progress banners emitted from comm/usb_ota.c and core/gallery_store.c
    extra_ui_status_files = [
        REPO_ROOT / "firmware" / "main" / "comm" / "usb_ota.c",
        REPO_ROOT / "firmware" / "main" / "core" / "gallery_store.c",
    ]
    progress_re = re.compile(r"notify_progress\s*\([^,]+,[^,]+,\s*\"(?P<text>(?:\\.|[^\"\\])*)\"")
    for extra_path in extra_ui_status_files:
        if not extra_path.exists():
            continue
        extra_clean = strip_c_comments(extra_path.read_text(encoding="utf-8"))
        for lineno, line in enumerate(extra_clean.splitlines(), 1):
            for m in progress_re.finditer(line):
                lit = extract_literal_chars_from_printf_fmt(decode_c_string(m.group("text")))
                checked_strings += 1
                check_text(lit, "lv_font_montserrat_16", montserrat_cps, extra_path.name, lineno, errors)

    if errors:
        print(f"[GLYPH AUDIT FAILED] {len(errors)} missing glyph issue(s):", file=sys.stderr)
        for e in errors:
            print(f"  - {e}", file=sys.stderr)
        return 1

    print(
        f"[GLYPH AUDIT OK] Verified {len(font_map)} custom fonts + Montserrat "
        f"across {checked_labels} labels / {checked_strings} UI text sites — 0 missing glyphs."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(audit())
