# Windows 宿主监控 Agent 全量代码审查与性能评估

审查基线为 `80c3983393e406f1066f066f7d420f3c68d5eea0`，Windows x64，Rust 1.100.1 GNU 工具链。范围涵盖 `host-agent-rs` 的 18 个 Rust 源文件、Cargo 配置和锁文件、构建脚本、两项嵌入资产和四个 PowerShell 入口。跨边界核对了固件串口协议与维护脚本的端口租约。厂商驱动及 PawnIO 模块按外部依赖审查。

## 结论

采集子进程、串口单槽最新值、按需加载 Direct2D 和复用 GDI 位图，适合保留。当前最值得优化的是**切断慢采集对调度的影响、保证重绘和更新交接正确、控制 ETW 的系统范围开销**。本机普通权限下子进程稳态请求约 1 ms 以内，现有证据支持先处理故障路径和可见 UI 的工作量。发布体积约 798 KiB，二进制大小与运行期内存应分别衡量。

前两轮记录中的若干问题已有对应修正。采集子进程提供故障隔离，ETW 交换链按公共窗口选择，串口建链重放已保存设置，维护脚本持有系统级端口租约，配置写入失败按指数退避。当前发现集中于这些机制在超时、重启、窗口恢复和设备身份变化时的边界行为。 [交换链公共窗口](../host-agent-rs/src/etw_fps.rs#L579) · [建链重放](../host-agent-rs/src/serial_link.rs#L252) · [维护租约](../tools/with_port_lease.ps1#L1) · [配置退避](../host-agent-rs/src/widget_state.rs#L43)

P1 表示优先修复的功能、数据或可用性问题，P2 表示次优先的恢复、兼容或性能问题。除实测栏外，下列触发路径以源码为证据。

## P1 发现

| 问题 | 影响和触发条件 | 修复与验收 |
|---|---|---|
| **慢采集仍挡住主调度，多个采集源共用故障域** | 父进程在处理控制消息前执行 `sample()`。常驻每轮可等至 80 ms，10 Hz 时上限约 33 ms。超时销毁 worker 另等至 150 ms，进程创建和同步管道写也在该线程上。子进程逐个调用 AMD CPU、GPU 和 ETW，启动先探测 GPU；任一厂商调用持续阻塞，可以使其余设备数据和 FPS 一起停更。若串行冷启动经过 80 ms 才回包，当前 1 Hz 路径可能到下个 tick 才消费已完成的回复。 [主循环](../host-agent-rs/src/main.rs#L399) · [回复等待和析构](../host-agent-rs/src/collector.rs#L100) · [硬件调用顺序](../host-agent-rs/src/main.rs#L179) | 独立监督线程拥有进程、管道和重启期限，以有界最新值和完成信号通知调度。CPU/RAM 与控制命令不等驱动。记录卡顿来源，连续失败时按 backend 退避或停用。用假 worker 注入 200 ms、6 s、无回复和异常退出，验证切页、停止、USB 维护交接和 CPU/RAM 刷新。 |
| **副屏把窗口重画请求当作遥测去重** | 收到 `WM_PAINT` 时，处理函数直接消费失效区域。若尺寸和快照未变化，渲染器会跳过实际提交。代码没有显式区分 Windows 要求恢复画面与应用发现遥测变化两个入口，依赖保留表面继续可用。源码确认跳过提交的路径，尚未在桌面上复现可见空白。 [跳过提交](../host-agent-rs/src/desktop_render.rs#L265) · [WM_PAINT](../host-agent-rs/src/desktop_widget.rs#L658) | 普通窗口失效、显示变化、重建及恢复能强制重画。遥测增量按各页真实组件矩形计算。用全量绘制像素作基准，每次仅改变一个指标或名称，逐页对比结果并覆盖遮挡、缩放和目标重建。 |
| **安装更新的成功判据止于文件** | 脚本先替换安装件，再处理任务调度及启动。过渡阶段按类名向窗口发关闭消息，按映像名轮询，未将目标窗口、旧父进程和 collector 绑定到一次明确交接。新进程抢不到 singleton 可以正常返回，脚本仍可显示完成。部署脚本最终验证磁盘哈希，任意同名进程也可能被显示为运行中。 [安装和重启](../host-agent-rs/scripts/install_autostart.ps1#L71) · [部署成功判据](../host-agent-rs/scripts/deploy.ps1#L95) · [单实例失败](../host-agent-rs/src/main.rs#L350) | 独立安装锁串行化更新，确认旧实例 PID 和路径，新实例报告 PID、构建 ID、取得 singleton、准备好托盘和首帧。收到就绪信号后才宣告成功。保留已知可运行版本直到就绪，覆盖启动失败、进程不退出和并发更新。 |
| **采集退出可能遗留仍启用的 ETW 会话** | 平常退出会 StopTrace，但 worker 被父进程结束时无法走析构。会话由该子进程创建，Windows 可在进程退出后保留会话；代码只在下一次同模式 worker 启动时检查并回收。切换 Demo、退出 Agent 或长期退避时，遗留会话可继续产生系统追踪开销。 [强杀路径](../host-agent-rs/src/collector.rs#L100) · [会话持有与回收](../host-agent-rs/src/etw_fps.rs#L410) · [正常停止](../host-agent-rs/src/etw_fps.rs#L536) · [Windows StartTrace 生命周期](https://learn.microsoft.com/en-us/windows/win32/api/evntrace/nf-evntrace-starttracea) | 将会话控制权交给独立且有恢复能力的监督侧，或在确认 worker 退出后由监督侧核对 GUID 并清理己方会话。常驻与诊断分开。模拟挂死后退出、进入 Demo，再用系统会话清单验证 provider 停止。 |

## P2 发现与模块覆盖

| 模块 | 证据和处理方向 |
|---|---|
| **控制队列与退出** | 主控制队列无界，每轮只处理一条。窗口滑块、设备事件和清单刷新在调度等待期间可以排队，过时修改会延后退出或租约。退出又无期限等待 UI 线程和配置写盘线程。状态型命令用最新值合并，退出、维护交接单独交付；记录排队时间及各退出阶段。保留 UI 线程内部的 HWND 和 COM 所有权。 [控制通道](../host-agent-rs/src/main.rs#L362) · [退出顺序](../host-agent-rs/src/main.rs#L470) · [UI join](../host-agent-rs/src/ui_threads.rs#L13) · [配置 flush](../host-agent-rs/src/widget_state.rs#L58) |
| **传感器缓存与时钟** | 14 字段内部有效位已就绪，但统一 6 s TTL 与低频 5 s 周期贴得太近，一次失败即可能出现可见跳变。硬件字段记请求开始时间，主机绘制和串口统计记外层 tick 开始时间，缺少实际设备完成时间和各字段序号。缓存需要区分最新有效值、过期、权限拒绝及读取失败，按字段和采样频率定义 TTL。 [IPC 时间](../host-agent-rs/src/collector.rs#L175) · [缓存](../host-agent-rs/src/metrics.rs#L48) |
| **PawnIO / CPU** | 现有物理核遍历每核约两次 MSR 调用并切换线程亲和性，8 核约 16 次 MSR 调用，64 核约 128 次，另有温度与封装能量读取。该路径既可能占用 CPU，也可能扰动高核心数或多 CCD 机器的电源状态。MHz 是被选 SMT 线程按 MPERF 加权的活动频率估算，需对外明确口径。功率按封装能量 MSR 的时间差分估算，温度是单路 Tctl；多封装未做显式包选择。芯片/拓扑矩阵优先验证，再决定将逐核频率独立降频或使用经过验证的批量读。 [拓扑与亲和性](../host-agent-rs/src/amd_pawnio.rs#L61) · [功耗与频率](../host-agent-rs/src/amd_pawnio.rs#L328) |
| **AMD ADL 与 NVIDIA NVML** | 设备以离散优先、显存大小及能否读出指标选定。它可能与实际渲染设备不同；切换设备时用显示名称作为缓存失效条件，同型号设备或同名重建可沿用旧字段。NVML 枚举阶段重复读显存，并对候选做整套读数；AMD 板卡功率/ASIC 功率、边缘/热点温度会共用同一显示字段。引入 PCI/LUID 与设备代次，记录传感器口径及厂商返回码。选卡时先读最少的识别信息，后台比对混合显卡的唤醒次数和功耗。 [选卡](../host-agent-rs/src/main.rs#L141) · [ADL 选择及回退](../host-agent-rs/src/amd_adl.rs#L162) · [NVML 枚举](../host-agent-rs/src/nvml.rs#L94) · [缓存失效](../host-agent-rs/src/collector.rs#L198) · [NVML 初始化与释放](https://docs.nvidia.com/deploy/nvml-api/620/api/group__nvmlInitializationAndCleanup.html) |
| **ADL FFI 与长期内存** | ADL 分配回调把所有分配保存在全局 Vec，销毁上下文时才统一清理。稳态回调是否继续分配取决于 SDK/驱动，不应仅从源码判定实际泄漏。记录回调次数/累计字节，核对 SDK 的所有权与对齐保证；把分配统计与上下文代次绑定。按函数区分 ABI、厂商状态码及 Win32 句柄，避免继续增加无约束 `transmute_copy` 和无使用需求的 `unsafe impl Send`。 [分配](../host-agent-rs/src/amd_adl.rs#L61) · [销毁](../host-agent-rs/src/amd_adl.rs#L247) · [AMD ADL SDK](https://github.com/GPUOpen-LibrariesAndSDKs/display-library/blob/master/include/adl_defines.h) |
| **系统 CPU / RAM** | 单处理器组的 `GetSystemTimes` 差分和 `GlobalMemoryStatusEx` 路径较短；多组用 PDH，初始化失败有重试，但初始化成功后若持续采集失败，仍保持旧 query。连续失败时重建并清差分基线，验证 64+ LP、休眠恢复和 CPU 限制。内存指物理使用量，界面若写 GB 应和计算单位 GiB 对齐。 [系统计数器](../host-agent-rs/src/sys_info.rs#L42) |
| **ETW 开销、时延和解释** | provider 按 ID 过滤，前台 PID 在消费回调里过滤，其他进程仍可产生日志。会话实时 flush 为 1 s，所以提高主循环 Hz 不能单独提供实时 FPS。每逻辑处理器的缓冲下限可能使实际缓冲高于源码注释中的 1 MiB。先记录实际分配、事件速率、损失与事件时间到消费的分布，再试前台 PID scope filter、无订阅时关闭、忽略前台进程时停用 provider。当前统计的是 Present Start 间隔，可能含未成功或未显示的提交；`1% Low` 是当前窗口最慢 1% 帧时间均值的倒数，另被平均 FPS 限制。需要明确标记提交 FPS，用同口径 PresentMon 做对照。 [过滤与事件](../host-agent-rs/src/etw_fps.rs#L182) · [缓冲](../host-agent-rs/src/etw_fps.rs#L239) · [计算](../host-agent-rs/src/etw_fps.rs#L568) · [ETW 缓冲与 flush](https://learn.microsoft.com/en-us/windows/desktop/ETW/event-trace-properties) · [PID 过滤](https://learn.microsoft.com/en-us/windows/desktop/api/evntprov/ns-evntprov-event_filter_descriptor) · [PresentMon 原始事件与处理](https://github.com/GameTechDev/PresentMon/blob/main/PresentData/PresentMonTraceConsumer.cpp) |
| **ETW 数据健康** | 无受支持前台、暂无帧、全部交换链过期时可能同样输出零；丢事件约每 10 s 查一次，查询失败未反映到源状态。对外区分无跟踪对象、预热、有效和丢失，使用累计丢失计数与消费延迟给窗口打质量标记。固定 8 条链和环可保留；先测互斥锁竞争和丢事件，再考虑调整 ring 或改变快照交接。 [会话健康与前台](../host-agent-rs/src/etw_fps.rs#L495) · [固定窗口](../host-agent-rs/src/etw_fps.rs#L580) |
| **串口与协议** | 无外设每 10 s 重探，当前多个候选顺序打开/握手，共用同一线程处理维护命令。已连接只验证握手一次；主机写成功无法确认外设仍解析和显示。设备若重启且 COM 句柄仍可写，已记录为发送的设置没有自动重新同步。恢复传输时缓存帧也没有按年龄检查。建议先做驱动调用耗时与外设重启测试，再引入可取消 I/O、探测间隙检查租约、握手续费时统计、连接代次和状态重放。保留 v1 帧兼容，若需要送达语义，用独立回执/版本协商。 [串口超时与握手](../host-agent-rs/src/serial_link.rs#L85) · [重试与发送](../host-agent-rs/src/serial_link.rs#L297) · [帧](../host-agent-rs/src/metrics.rs#L118) · [固件握手](../firmware/main/comm/protocol.c#L151) |
| **任务栏像素条与托盘** | 任务栏在每次尝试渲染前查询 DPI 和停靠位置，另有 1 s 定时器轮询全屏/Z 序。渲染键的每秒 tick（历史与心跳）会使静止指标也触发一帧，UpdateLayeredWindow 提交整个像素面。优先合并遥测和几何事件，保留低频恢复检查；测高 DPI、自动隐藏、主屏切换及 Explorer 重启。全屏判断基于主屏矩形，托盘 NIM_ADD/MODIFY 的失败未留可见诊断。 [GDI 路径](../host-agent-rs/src/taskbar_pixel.rs#L892) · [整面提交](../host-agent-rs/src/taskbar_pixel.rs#L975) · [托盘恢复](../host-agent-rs/src/tray.rs#L649) · [Win32 提交语义](https://learn.microsoft.com/en-us/windows/desktop/api/winuser/nf-winuser-updatelayeredwindow) |
| **桌面渲染与资源生命周期** | 资源有按需加载、窗口关闭释放及 EndDraw 失败丢目标；DLL 映射按进程保留。局部裁剪仍执行整页绘图和格式化；功耗变化还会把主体扩大为整段。先修像素正确性，再用显示精度比较、将文字与静态装饰缓存或按模块绘制，最后调 66 ms 动画和历史推进。软件 Direct2D 路径仍应测 DWM 资源和设备重建。 [动画](../host-agent-rs/src/desktop_widget.rs#L537) · [绘制与失败重建](../host-agent-rs/src/desktop_render.rs#L184) · [有界文字缓存](../host-agent-rs/src/d2d_loader.rs#L87) · [Direct2D 目标生命周期](https://learn.microsoft.com/en-us/windows/win32/api/d2d1/nn-d2d1-id2d1hwndrendertarget) |
| **Studio、维护与子进程** | Studio 可见时每 500 ms 检查采样序号，各标签都会因变化重绘；后台清单启动 PowerShell、扫描并排序备份、可能重复 hash 同一文件。外部进程在背景等待但无超时，关闭重开可再次发起清单任务；固件恢复在打开文件选择框前已交接串口。改成按页订阅、清单操作超时并合并、流式/按版本缓存散列，先选文件再取得租约；用窗口代次丢弃异步过期结果。现有按 COM 命名的系统互斥应保留，验收重插后变 COM 号与多个 Agent 会话。 [Studio 定时器](../host-agent-rs/src/studio_window.rs#L2350) · [清单与租约](../host-agent-rs/src/studio_window.rs#L1722) · [恢复入口](../host-agent-rs/src/studio_window.rs#L2143) · [外部进程](../host-agent-rs/src/windows_process.rs#L129) · [端口互斥](../tools/with_port_lease.ps1#L1) |
| **偏好持久化** | 异步防抖、失败退避和同目录替换已存在；落盘没有显式把文件内容刷盘。若产品要求掉电保留最新配置，需另定义持久性边界，测试文件和目录不可写时的提示、关机及会话切换。偏好文件按用户存储，进程 singleton 按登录会话区分；同用户跨会话并发时仍按整个文件最后一次替换决定。 [配置写入与退出](../host-agent-rs/src/widget_state.rs#L26) · [文件替换](../host-agent-rs/src/widget_state.rs#L251) · [单实例范围](../host-agent-rs/src/main.rs#L263) |
| **构建、启动与诊断** | Windows x64 要求已显式检查。Release 使用尺寸级 `z`、LTO、strip 及 panic abort，建议在渲染热点测过之后再做 `z/2/3` 同机对照。声明 `rust-version`，在发版记录 commit、工具链和二进制 hash。托盘初始化和采集/部署故障需要结构化健康信息，崩溃日志应有大小上限。 [构建脚本](../host-agent-rs/build.rs#L207) · [Release 配置](../host-agent-rs/Cargo.toml#L44) · [日志](../host-agent-rs/src/main.rs#L288) · [计划任务](../host-agent-rs/scripts/install_autostart.ps1#L82) |

## 本机验证

| 验证 | 结果 |
|---|---|
| Release 检查、测试和独立构建 | `cargo check --locked --all-targets --release`、`cargo test --locked --release`、`cargo build --release --locked --offline` 成功。12 项现有测试通过。四个 PowerShell 脚本静态语法解析均为零错误。工具链缺少 Clippy。 |
| PE 和资产 | 独立构建为 816,640 B、AMD64 GUI，实查 5 个 RT_ICON 和 1 个 RT_GROUP_ICON，常规导入表无 D2D1、DWrite、ADL 或 NVML。独立构建 SHA-256 为 `CFBE1CD4E93B147333D6F346B3370046EB007E666B1271B4DD9DC626C536CD9D`，工作区既有 EXE 的摘要不同。PawnIO 资产摘要为 `DAE74615761B78BDF064DFB3E136252DDCC6FC727D88F14738D0E5800D427A91`。运行验证使用刚从源码构建的副本。 |
| 普通权限诊断 | Ryzen 7 9850X3D / Radeon RX 7800 XT。CPU/RAM 与 ADL2 GPU 字段有数据，PawnIO 返回需管理员权限。主机 CLI 以 `--` 展示缺失字段，串口 v1 帧以数字零兼容。ETW 启动两个 provider，桌面场景读到 0/0。本机 provider 元数据确认 DXGI 42/55 与 D3D9 1 的指针和 Flags 布局。 |
| 独立采集子进程，20 次请求，间隔约 1 s | 首包 185.8 ms，19 次稳态往返 P50 0.674 ms、P95 1.039 ms（最近秩，P95 即本组最大值）。结束前工作集 18.55 MiB、私有提交 14.34 MiB、201 个句柄、7 个线程，累计 CPU 时间约 0.172 s，收到 quit 后正常退出。间隔略短时个别请求绕过 950 ms 硬件采样门槛，因此该分布包含快路径。 |

已有常驻实例运行，保留了其状态。本轮未取该进程的数据作为当前构建的基准。上述数字覆盖独立采集进程的短测，整机开销还包括 Agent 调度与 UI、ETW 内核缓冲和 provider、DWM，以及驱动造成的设备唤醒。管理员 PawnIO、NVIDIA 或混合显卡、真实 USB/设备重启、前台游戏高帧率、待机恢复、Explorer 重启、真实部署和长稳均需专项验收。

## 实施和验收顺序

1. **先恢复确定性。** 修采集交接、ETW 会话清理、重绘和部署就绪，增加可重复的假 worker、虚拟 COM、脏区图像比对和热升级失败用例。建议初始门槛为厂商请求挂住时，主机 CPU/RAM 仍保持配置节拍，退出和维护命令到达协调线程的 P99 小于 100 ms。实际关闭和串口释放另设计时。
2. **再降低稳态工作量。** 对仅托盘、任务栏、浮窗各页、Studio 各页分别测试，覆盖 0.2 / 1 / 10 Hz、普通 / 提权、单屏 / 双屏和 100% / 200% DPI。用 WPR/WPA 记录主进程、collector、provider 和 DWM 的 CPU、上下文切换、唤醒、ETW buffer 损失；同时保留 Private Bytes、工作集、GDI/USER 与线程数。每种模式预热后多轮，报告 P50/P95/P99、样本量和设备电源状态。优化项按每轮耗时和唤醒的可重复差值排序。
3. **把延迟分段。** 从真实设备读数完成到发布、投递 UI、成功绘制、宿主 `WriteFile` 完成分别取时间。USB 到设备实际显示用固件回执或外部观测。FPS 用 ETW 事件自身 QPC 计算年龄。1 Hz、10 Hz 的数据新鲜度应单列，避免把采样周期与发布后延迟混在一个指标里。
4. **做 24–72 小时长稳。** 持续跟踪总 CPU、私有提交和句柄走势，穿插休眠、显示器/DPI 变化、Explorer 重启、COM 拔插与重枚举、热更新和进程异常退出。覆盖 DXGI/D3D9 开始/停止、多交换链、前台切换和丢事件；支持的 AMD 世代、多 CCD、64+ 逻辑处理器及 AMD/NVIDIA 混合平台分开验证。验收应核对各资源在故障恢复后回到稳态带内，无持续单向增长，也无遗留 ETW 会话。
