# CaseSubscreen 固件（ESP32-P4X + FL51277 + LVGL 9）

面向 **ESP32-P4X + ESP32-C5 AIBox R3** 与 **10.11" `440×1920` FL51277 RGB888 60Hz In-Cell 触控屏** 打造的 Monolith 5 页机箱副屏固件。

## 模块划分

- `components/bsp_display/` 直接初始化 FL51277 双通道 MIPI-DSI 和 SY7200 背光，管理三块 DPI 帧缓冲、PPA 搬运和 LVGL 9 调度。
- `components/bsp_touch/`：共享 `I2C1`（GPIO28/29，保护同总线 AXP2101 `0x34`）+ Sitronix `0x55` TDDI 触控驱动（不翻转共用复位脚 GPIO26，防粘连与启动竞态）。
- **main/core** 处理遥测插值、60 秒历史、音频、图库和本地偏好。
- **main/comm** 处理 TinyUSB CDC、协议解析和双分区 OTA。
- **main/ui** 包含 MON、AUD、GAL、PAD 和 LIF。MON 内置 Swiss、Braun、Matrix 和 Avionics 四套表盘。

## 显示与调度

- 显示扫描目标为 60 Hz。动画、音频和红警的模型定时器周期为 16 ms，静态监控、时钟和控制页为 100 ms，息屏维护为 1 秒。触控、PC 请求、OTA 进度和 LVGL 自身的定时器都可以提前唤醒任务。定时器周期不能用作实测帧率。
- 每块 DPI 缓冲记录自己尚未同步的矩形。矩形合并不会增加总拷贝面积，单块超过 64 个区域时改为整帧同步。PPA 最多排入四个任务，等待全部完成后才提交扫描地址。旋转、结束滑动或提交出错时重新同步三块缓冲。
- 滑动从两块 RGB888 快照拼出内容，顶部 2 行和底部 76 行由实时画布提供。快照按 128 字节对齐。仅在画布已经就绪且未发生防残影位移时用 PPA 捕获当前页，其他情况从 LVGL 控件树生成快照。快照不可用时回到实时绘制。
- LVGL 的 FreeRTOS 绘制同步占用默认任务通知槽。显示调度使用单独的静态信号量和原子事件位。

## 调整 UI

以下路径相对 `main/ui/`。LVGL 负责对象、文字、触摸和局部刷新，页面组合控件并传入数据。

| 要改的内容 | 修改位置 |
| --- | --- |
| 黑白主题色、字体和公共尺寸 | `ui_theme.c` 保存调色板，`ui_theme.h` 定义字体和尺寸。顶部色条和底栏高度分别由 `UI_ACCENT_H`、`UI_FOOTER_H` 控制 |
| 表盘排版和数据绑定 | `face_*.c`。例如 Matrix 里的点距、点径和行列数在 `face_matrix.c` 集中配置 |
| 音频、图库、按键和生活页 | 对应的 `mode_*.c` |
| 标签、细线、卡片和胶囊进度条 | `widgets/ui_base.c`。进度条创建时传入宽高，更新时只传百分比和颜色 |
| 点阵、刻度、波形、功耗和底部导航 | `widgets/` 下的 `ui_dots`、`ui_meter`、`ui_scope`、`ui_power`、`ui_dock` |

页面持有组件状态，生命周期必须覆盖对应的 LVGL 对象。点阵和波形组件在创建时复制样式配置，后续通过更新函数修改数据，由组件决定重绘范围。

滑动时每块帧缓冲单独记录底栏是否需要同步。首次使用、底栏内容变化或重新同步时才需要复制底栏。三块缓冲都更新后，底栏不变的每个滑动帧可少复制 100,320 字节（440 × 76 × 3）。

## 回归检查

在 `firmware` 目录完成 `idf.py build` 后运行以下检查。画面对照使用项目的 RISC-V GCC 和 LVGL，需要 `qemu-system-riscv32`，可用环境变量 `QEMU_RISCV32` 指定可执行文件路径。

```powershell
python tools/check_lvgl_glyphs.py
python tools/check_ui_frames.py
```

`tests/render_faces.c` 覆盖四套 MON 表盘、黑白主题和底栏五种选中状态，共 72 帧。脚本将每帧 440×1920 RGB888 输出与重构前的 `tests/faces.sha256` 比对，列出发生变化的场景。其余四页的内部画面仍需单独验收。

本次重构对照中，排除 8 帧首次绘制后，64 帧更新的 LVGL 刷新矩形总面积从 17,256,864 降至 16,187,026 像素（约 6.2%），矩形数量从 504 增至 522。该统计只反映这些输入下的绘制范围，不能推算实机帧率或 CPU 占用。

在 firmware 目录用 C11 编译器编译 tests/test_frame_plan.c，运行后退出码 0 表示通过。测试覆盖矩形合并、容量上限、441 个切页位置、旋转坐标和 4096 轮随机三缓冲模拟。随机画面为 64×80，逐像素对照完整画布。

实机验收时应分别检查正装和倒装的快速往返滑动、触摸短按、切页中途换主题、息屏后主机与触摸唤醒、图库视频返回前台，以及计时器和高温报警。C 测试不模拟 PPA 中断、PSRAM 缓存一致性或实际 MIPI 扫描。

## 构建与烧录

```powershell
# 激活 ESP-IDF 6.1 环境后
cd firmware
idf.py build
idf.py -p COMx flash monitor
```
