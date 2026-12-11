# Windows 宿主监控 Agent 第二轮审计

2026-12-11，Windows x64。审查对象为当前工作区，包含未提交改动。项目 Release、独立验证 Release 和本机安装件的 SHA-256 均为 `E77E89821F535CF387431790B5687C3708FBE01ADD04B4ED1AA16F921FBDF7DA`。

## 优先处理

1. **P1 · 前台游戏切换交换链后，FPS 和 1% Low 都可能取自已停用的链。已离线复现。** 用当前源码中的跟踪器和计算函数输入同一 PID 的两条链。A 先以 240 FPS 呈现一秒后停止，随后 B 以 60 FPS 连续呈现一秒。算法返回 240.00002 / 240.00002。每条链用自己的最后事件作一秒窗口终点，旧链在 2.5 秒宽限期内仍保有全部历史票数。以最新有效事件为公共窗口终点，并单独处理 ETW 批量交付延迟。验收应包含换链、同时渲染和所有链停帧三种序列。[选链与计算](../host-agent-rs/src/etw_fps.rs#L568)
2. **P1 · 卡住的硬件调用仍能冻结整个采样和正常退出。源码确认阻塞路径，未注入驱动挂死。** PawnIO、ADL/NVML、ETW 重建与控制命令由同一采样线程执行。若同步驱动调用不返回，托盘仍可能响应鼠标，但读数不再更新，维护拿不到串口交接确认，主线程最终等待 worker 退出。逐字段有效期也只在新采样时计算，界面可持续显示旧值和 LIVE。先按独立时钟显示样本年龄和过期状态。需要对驱动硬挂提供恢复保证时，应采用可重启的隔离采集进程。只在线程外围加超时无法取消已进入的驱动调用。[采样与退出](../host-agent-rs/src/main.rs#L405) · [浮窗 LIVE 判据](../host-agent-rs/src/desktop_widget.rs#L520)
3. **P1 · 普通权限下的缺失值会变成真实读数或总功耗。** 缓存内部有有效位，但过期数值填零；CLI 直接打印，Studio 将两个功耗无条件相加。CPU 无权限而 GPU 为 69 W 时，TOTAL DRAW 会显示 69 W。另一路在 APERF/MPERF 与硬件 P-state 读取失败时还会用基准频率作为有效当前频率。所有本机显示应保留缺失状态，总量仅在两个分项都已知时显示，协议 v1 的数字兼容可留在编码边界。ETW 不可用返回的两个零也会被缓存标成有效。[缓存](../host-agent-rs/src/metrics.rs#L52) · [合计](../host-agent-rs/src/studio_window.rs#L1099) · [频率回退](../host-agent-rs/src/amd_pawnio.rs#L375) · [ETW 返回值](../host-agent-rs/src/etw_fps.rs#L495)
4. **P1 · 刷写期间退出并重开 Agent，会失去跨进程维护互斥。** BUSY 与串口租约只存在于本次 Agent 中，实际操作由独立 PowerShell 子进程完成。Agent 退出后子进程可继续；下次启动的 Agent 会重新探测，并允许发起第二次维护。Windows 串口独占可拒绝同时打开，但无法覆盖 flash-id、等待用户确认和下一次打开串口之间的空档。应让维护进程持有按设备标识区分的系统级租约，直到操作结束。可用假设备测试，无须实际写 Flash。[租约](../host-agent-rs/src/studio_window.rs#L1529) · [子进程](../host-agent-rs/src/windows_process.rs#L60) · [恢复脚本](../tools/restore_factory_flash.ps1)
5. **发布阻断 · 交付当前改动时需包含两个新增模块。** 当前 Git 状态中 `ui_threads.rs` 和 `windows_process.rs` 均未跟踪，入口已经依赖它们。本机带工作区文件可以构建；仅交付已跟踪文件的差异会漏掉编译输入。应在干净检出中执行锁定依赖的 Release 构建和测试。[入口](../host-agent-rs/src/main.rs)

## 其余代码发现

| 路径 | 触发条件、影响与处理方向 |
|---|---|
| [GPU 重建](../host-agent-rs/src/main.rs#L215) | 同一轮先用旧 reader 填充 m，再重建 reader、更新名称、清缓存，最后又把 m 写回。设备变更时可能把旧卡的温度、功率和容量配给新卡。先重建再读，或丢弃本轮旧 GPU 字段。 |
| [多 GPU 候选](../host-agent-rs/src/nvml.rs#L99) · [ADL](../host-agent-rs/src/amd_adl.rs#L168) | 先固定一张候选卡，再在上层测试传感器。如果最大显存卡没有可用遥测，其他同厂卡即使可读也不会入选。在枚举期间验证候选，保留可读设备及稳定标识。需要混合显卡实机验收。 |
| [CPU 拓扑](../host-agent-rs/src/amd_pawnio.rs#L75) · [系统 CPU](../host-agent-rs/src/sys_info.rs#L34) | 每核仅选最低位逻辑处理器，受限亲和性下可能漏掉允许使用另一个 SMT 线程的核心。多组机器创建 PDH 计数器失败后又回到 GetSystemTimes，超过 64 个处理器时只反映调用线程的主组。应区分单组与计数器失败，并标明覆盖范围。[微软 API 定义](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getsystemtimes) |
| [串口启动](../host-agent-rs/src/serial_link.rs#L230) | 页码、亮度在首次启动时均为 None，直到用户再次操作才进入待发送状态。已保存的主机亮度与设备值不同时，初次握手不会使二者一致。若以主机为准，应在建链前装入已保存值；若以设备为准，则需要读回。 |
| [浮窗绘制计时](../host-agent-rs/src/desktop_widget.rs#L528) · [渲染](../host-agent-rs/src/desktop_render.rs#L204) | render 无返回值，创建目标失败或 EndDraw 失败也会推进“已绘制”序号；独立读取的共享序号还可能比平滑数据使用的序号更新。返回提交结果，并让序号与实际绘制快照绑定。USB 指标终点为宿主 WriteFile 完成，屏幕显示延迟要另测。[EndDraw 返回语义](https://learn.microsoft.com/en-us/windows/win32/api/d2d1/nf-d2d1-id2d1rendertarget-enddraw) |
| [诊断视图](../host-agent-rs/src/studio_window.rs#L1067) · [延迟窗口](../host-agent-rs/src/metrics.rs#L195) | 标题固定 1 Hz，端口探测提示 2 秒，实际空闲重探间隔 10 秒。无样本时分位数显示 0.0；64 个样本的最近秩 P99 等于最大值。显示配置频率、实际周期、样本数，无观测显示空值。 |
| [窗口恢复](../host-agent-rs/src/desktop_widget.rs#L1052) · [Studio Resize](../host-agent-rs/src/studio_window.rs#L350) · [任务栏提交](../host-agent-rs/src/taskbar_pixel.rs#L995) | 浮窗恢复位置按主屏坐标裁剪，可能从副显示器被移回。Studio 忽略 Resize 失败并返回成功；任务栏在 UpdateLayeredWindow 前更新缓存键，失败也当作提交。同一状态应允许重试，恢复位置用保存矩形对应的显示器工作区。 |
| [配置写入](../host-agent-rs/src/widget_state.rs#L25) | 持续权限或磁盘错误时，在无新改动的情况下约每 400 ms 重试一次，退出时最后一次失败会静默丢弃。按错误退避、合并最新值并暴露持久化健康状态。 |
| [维护清单](../host-agent-rs/src/studio_window.rs#L1474) · [恢复入口](../host-agent-rs/src/studio_window.rs#L1835) | 恢复使用修改时间最新的镜像，同一设备不同历史版本无法从 Studio 选择。MAC 和摘要确认有价值，但不能表达用户想要的版本。安装目录外的项目定位还依赖固定 D 盘路径。备份结束也缺少主动清单刷新。 |
| [自启](../host-agent-rs/scripts/install_autostart.ps1#L13) · [快捷启动脚本](../host-agent-rs/scripts/launch_virtual_subscreen.ps1#L3) | 已安装的登录任务使用受保护目录；独立浮窗启动脚本仍对开发构建执行 RunAs。本机开发 EXE 的兼容性标签也为 RUNASADMIN。Check 模式未核验登录触发器、运行用户及工作目录，任务指向正确文件仍可能无法按预期登录启动。 |
| [提权交接](../host-agent-rs/src/windows_process.rs#L78) | 子进程在确认打开旧进程后无限期等待退出。若旧进程卡在采集或退出路径，新进程将一直等待且不能开始监控。需要双方共享失败状态和有界等待。 |
| [工厂加载](../host-agent-rs/src/d2d_loader.rs#L32) · [图标构建](../host-agent-rs/build.rs#L163) | OnceLock 会缓存首次 DLL 加载失败得到的空句柄，之后打开窗口无法重试。图标对象固定 AMD64 且 CPU 代码导入 x86_64，当前构建范围应明确为 Windows x64。图标缺失/解析失败只产生警告，发版宜校验 PE 资源。 |

## 性能优化顺序

1. 把采集、控件唤醒、成功绘制、宿主写完及样本年龄分开计时。先修正失败样本与序号，再以线程 CPU 和可见窗口面积定位开销。保留串口独立线程、仅保留最新遥测帧，以及按需创建 Direct2D 资源的设计。
2. 当浮窗可见时，平滑动画按 66 ms 唤醒；一次数值变化会多次重绘整个表盘主体。优先只重绘发生可见变化的区域，验证每一页的画面和显示延迟。任务栏缓存键含 sample_count，每次采样必定重画，即便仅心跳灯变化。10 Hz 模式尤其应分离采集频率、动画频率和静态文字更新。[浮窗](../host-agent-rs/src/desktop_widget.rs#L386) · [任务栏](../host-agent-rs/src/taskbar_pixel.rs#L976)
3. 对设备变更按类型合并通知，避免无关 USB 事件也触发显卡上下文重建。普通权限获得明确的 PawnIO 拒绝访问结果后，当前进程的令牌不会随时间自动提权，可等显式配置变化再重试。[重探](../host-agent-rs/src/main.rs#L210)
4. FPS 选链和复制间隔数组仍需与 ETW 写入方共用互斥锁。先修正选链，再在高帧率和多交换链条件下测持锁时间及丢事件。固定环形数组和锁外计算慢帧分位可以保留。ETW 统计的是应用 Present 调用节奏，实际扫描显示、被丢弃的帧及输入到显示延迟需要独立证据。

## 本机常驻开销

使用与发布构建哈希相同的安装件、普通权限、真实硬件采集、默认 1 Hz，指定不存在的 COM 口。每次新建独立配置目录，预热 3 秒，采样 15 秒。按托盘、任务栏、任务栏加浮窗及逆序各运行一次，逐进程枚举 HWND 验证可见状态。浮窗使用矩阵表盘；CPU 为进程 CPU 时间增量除以墙钟时间和逻辑处理器数。内存为各窗口每秒采样的中位数。

| 模式 | 整机 CPU，两轮 | 工作集，两轮（MiB） | 私有提交，两轮（MiB） |
|---|---:|---:|---:|
| 仅托盘 | 0.000% / 0.000% | 20.01 / 20.01 | 14.54 / 14.42 |
| 托盘加任务栏 | 0.000% / 0.000% | 20.73 / 20.50 | 15.05 / 14.65 |
| 再加浮窗 | 0.221% / 0.039% | 41.39 / 41.19 | 29.69 / 29.48 |

浮窗开启后工作集多约 21 MiB，私有提交多约 15 MiB，两轮方向一致。CPU 波动大；读到零表示这段采样中进程计时未分辨出增量。它不能证明零开销。这组数据比较同一版本的三种模式；上一轮新旧版本短测未显示稳定 CPU 优势。普通权限无法覆盖管理员 PawnIO 的成本。真实设备传输、NVIDIA、游戏高帧率、系统休眠恢复和 24–72 小时资源趋势尚缺实机数据。

## 验证范围

重新执行 Release 离线锁定依赖测试，8 项通过。通过本机 provider 元数据核对 DXGI 42/55 和 D3D9 1 的指针与 Flags 布局。额外的双交换链复现直接使用当前 Rust 实现；其余标注为源码路径的问题未作驱动故障注入。串口命令与固件 v1 的 PONG 及 14 字段帧相符；当前固件源码超时为 7.5 秒，已刷设备上的版本需要单独核实。审查覆盖全部 17 个 Rust 源文件、Cargo 配置、锁文件、图标构建、启动脚本、备份恢复和对端协议。嵌入的 PawnIO 模块作为二进制依赖审视，没有对模块机器码或第三方驱动做内部审计。
