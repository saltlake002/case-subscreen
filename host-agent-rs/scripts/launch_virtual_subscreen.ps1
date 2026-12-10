# -*- coding: utf-8 -*-
# 一键以管理员权限启动 Rust 上位机 + 纯原生 Direct2D 无框桌面悬浮副屏
$exe = (Resolve-Path (Join-Path $PSScriptRoot "..\target\release\case-subscreen-agent.exe") -ErrorAction Stop).Path
Start-Process -FilePath $exe -ArgumentList "--open-screen" -Verb RunAs
