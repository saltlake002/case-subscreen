# Windows 宿主监控 Agent 全量代码审查与性能评估

2026-12-11 · `host-agent-rs` 0.2.0 · 基准提交 `0948067` · Windows x64

**基准版本发布判断：该版本可以维持较低的平均 CPU 占用，但在诊断命令、串口停滞、部分显示配置和普通权限运行等正常使用条件下，仍可能停止采样、报告错误指标或退出。长期无人值守部署应先解决下列 P1。** 本次完成源码审查、独立构建、离线算法验证和在运行成品的被动观测。硬件拔插、故障注入及多日运行列入验收项目。

## 修复版验证记录（2026-12-11）

本机已迁移登录任务 `CaseSubscreenAgent`。程序和工作目录位于 `C:\Program Files\CaseSubscreen`，任务以当前用户的最高权限运行，失败后间隔一分钟重试，最多三次。安装件与独立 Release 构建的 SHA-256 均为 `E77E89821F535CF387431790B5687C3708FBE01ADD04B4ED1AA16F921FBDF7DA`。普通用户组对安装件只有读取和执行权限。迁移前后常驻进程 PID 均为 13328，启动时间均为 2026-12-10 23:54:57。

修复涉及独立串口线程、最新帧传递、维护期间串口独占、ETW 时间域与会话所有权、CPU 拓扑和 GPU 探测、逐字段有效期、窗口绘制与配置写入，以及镜像恢复前的摘要、容量、设备标识与人工确认。Release 离线构建通过，8 项回归测试通过，覆盖协议、指标过期、ETW 事件解析与长帧、离线串口维护、窄任务栏和五页中文渲染。发布程序通过演示、NaN 频率和普通用户权限下的本机 RX 7800 XT 单帧采样检查。

下文的代码行号、性能观测和故障描述针对基准提交。多日运行、真实刷写、驱动复位、游戏负载和登录触发仍属待验项目，表中的基准数值不能用作修复后的性能数据。

## 审查范围与证据

审查覆盖全部 15 个 Rust 源文件、Cargo 配置和锁文件、构建脚本、两份二进制资源、三个 PowerShell 入口及现有 Release EXE。向外追踪到固件接收协议、在线超时和 Studio 调用的备份、恢复脚本。Python 旧 Agent 和 ESP32 参考工程不属于本报告的宿主程序。

| 核验对象 | 结果 |
| --- | --- |
| 构建与成品 | Windows 11 Pro 26300，Rust 1.100.1，`x86_64-pc-windows-gnu`。在临时目标目录执行 `cargo build --release --locked --offline` 成功。现有 EXE 为 706,048 B（689.5 KiB），SHA-256 为 `3c08e7cba69d17adce09580ac1d72a79a2b3527259b73437d451ef9c06a82db3`。两份 PE 的所有节内容逐字节一致，整文件的 4 个差异字节位于 COFF 时间戳和 PE 校验和字段。 |
| 资源与加载 | 成品为 AMD64 GUI 子系统，资源中含 5 个 RT_ICON 和 1 个 RT_GROUP_ICON；常规导入表无 D2D1、DWrite、ADL、NVML。程序可按需加载这些 DLL，桌面窗口采用软件 Direct2D 目标。嵌入的 10,652 B PawnIO 模块与上游 0.2.11 发布包的文件摘要一致，SHA-256 为 `dae74615761b78bdf064dfb3e136252ddcc6fc727d88f14738d0e5800d427a91`。[构建脚本](../host-agent-rs/build.rs#L154) · [PawnIO 发布包](https://github.com/namazso/PawnIO.Modules/releases/tag/0.2.11) |
| 自动化与离线验证 | `cargo test --locked --offline` 编译通过，执行 **0 个测试**。临时程序调用原始 Rust 编码器，独立检查 1,004 帧的 XOR、字段数、哨兵字段顺序、控制帧与长度，最长 77 B（含换行）。另抽取原始帧环和统计逻辑运行确定性时间序列。协议字段与固件源码逐项核对，未通过真实 USB 传输。本机工具链未安装 Clippy。[编码器](../host-agent-rs/src/metrics.rs#L30) · [固件字段映射](../firmware/main/comm/protocol.c#L104) |

### 在运行成品的资源基线

本机为 Ryzen 7 9850X3D，16 个逻辑处理器，Radeon RX 7800 XT。通过进程句柄核对 EXE 完整路径。PID 13328，任务栏和桌面浮窗可见，Studio 关闭。观测开始于 00:15:24（UTC+8），每 5 秒读取一次，共 13 个点。未改变前台应用、窗口配置、ETW 会话或串口连接状态。结果代表该机器当时的桌面负载。

| 指标 | 观测结果 |
| --- | ---: |
| 60.007 秒内进程 CPU 时间 | 3.656 秒；平均占一个逻辑核的 **6.09%**，按 16 个逻辑核归一化为整机 **0.38%** |
| 工作集 / 私有提交 | **24.76–27.63 MiB / 34.79–38.92 MiB** |
| 内核句柄 / GDI 对象 / USER 对象 | **325–325 / 20–20 / 39–40** |
| 活跃 ETW 会话 | 实际 **32 × 64 KiB = 2 MiB** 缓冲。本次查询时 EventsLost、RealTimeBuffersLost 均为 0。本机 QPC 为 10 MHz。内核会话缓冲与进程的私有提交属于不同口径。 |

另取 45.001 秒，以 HWND 确认线程身份并读取线程 CPU 时间。进程共用 2.703 秒，其中桌面浮窗线程 1.047 秒（38.7%），任务栏线程 0.031 秒（1.2%），托盘线程在计时粒度内为 0，其余线程合计 1.625 秒（60.1%）。这给出了可直接定位的浮窗线程成本。其余线程需要栈采样才能区分软件渲染、硬件采集、ETW 和驱动工作。单次短窗口不能证实长期内存趋势、游戏负载开销或串口尾延迟。

## P1 · 优先修复

| 编号 | 触发条件与影响 | 修复与验收 |
| --- | --- | --- |
| 1. 最高权限自启指向普通用户可写的成品 | 本机任务的 RunLevel 为 Highest，Action 指向开发目录的 `target/release/case-subscreen-agent.exe`。只读 ACL 检查确认文件和父目录均向 Authenticated Users 授予 Modify。后续高权限登录启动所执行的内容缺少可信写入边界。驱动 DLL 按裸名搜索，Studio 还可从项目目录启动维护脚本。[注册脚本第 13 行](../host-agent-rs/scripts/install_autostart.ps1#L13) · [托盘注册第 342 行](../host-agent-rs/src/tray.rs#L342) · [库加载示例](../host-agent-rs/src/amd_adl.rs#L113) | 发布到写权限受限的安装目录，验证 EXE、父目录及高权限维护脚本的写权限。系统 DLL 限定 System32，厂商组件使用可信安装位置。保留开发模式的普通权限启动。用任务的真实 Action、RunLevel 和 ACL 验收两个注册入口。[Windows DLL 搜索顺序](https://learn.microsoft.com/en-us/windows/win32/dlls/dynamic-link-library-search-order) |
| 2. ETW 帧时间与采样时间不在同一时钟域 | 会话使用 QPC，消费者未设置 RAW_TIMESTAMP。ProcessTrace 默认把回调时间转为自 1601 年起的 100 ns 时间，代码却按 QPC 频率计算帧间隔，再用当前 QPC 判断过期。10 MHz 时两种刻度恰好相同，停帧后时间原点差异仍会让旧 FPS 持续显示；其他频率还会产生比例误差。[消费者第 460 行](../host-agent-rs/src/etw_fps.rs#L460) · [记录第 246 行](../host-agent-rs/src/etw_fps.rs#L246) · [过期判断第 545 行](../host-agent-rs/src/etw_fps.rs#L545) | 显式使用原始 QPC，记录时钟频率，从帧间隔到过期都用同一时钟。离线测试同一前台停止提交 30 秒、10 MHz 及其他频率。本次合成序列在统一时钟下得到 0/0，混用时间原点后仍得到 60/60。[Microsoft 对 RAW_TIMESTAMP 的说明](https://learn.microsoft.com/en-us/windows/win32/api/evntrace/ns-evntrace-event_trace_logfilew) |
| 3. 诊断命令会中断常驻实例的 FPS | `--once` 和 `--dry-run` 在单例检查之前进入完整引擎初始化。新实例启动 ETW 时先按固定全机名称 STOP；有控制权限时会停止现有实例的健康会话。旧消费者丢弃 ProcessTrace 返回值，来源状态仍可显示正常，不会自行重建。不同登录会话的 Local 单例也共享这个 ETW 名字。[诊断分支](../host-agent-rs/src/main.rs#L312) · [无条件停止](../host-agent-rs/src/etw_fps.rs#L394) · [消费者退出](../host-agent-rs/src/etw_fps.rs#L479) | 明确控制者所有权；诊断优先读取常驻快照，独立采集使用互不干扰的会话或报告冲突。仅清理可确认的孤儿会话。消费者异常退出更新状态、退避重建。以同时运行诊断时原会话持续产出为验收条件。 |
| 4. 串口背压能停止采样、控制与退出 | 探测、同步读写、硬件采样和命令处理共用一个 worker。每个 PING、控制帧、遥测帧在 WriteFile 后都调用 FlushFileBuffers，返回值被忽略。串口 flush 等待排空，不受配置的 500 ms 写超时约束。遇到停滞设备时，窗口仍可能响应但数值冻结，退出等待 worker.join；多个慢候选端口也会串行推迟首帧。[串口第 88 行](../host-agent-rs/src/serial_link.rs#L88) · [探测先于采样](../host-agent-rs/src/main.rs#L455) · [退出等待](../host-agent-rs/src/main.rs#L594) | 常规帧移除无条件 flush。将串口所有权放入独立、可取消的 I/O 循环，限制探测总预算。遥测只保留最新值，控制保留最新期望状态。用无响应、短写、拔线的替身测试采样间隔、退出期限与重连。[Microsoft 串口读写及 flush 语义](https://learn.microsoft.com/en-us/windows/win32/devio/read-and-write-operations) |
| 5. 桌面控制页可使整个 Release 进程退出 | 正常降级字符串 `PawnIO 需要管理员权限` 在 UTF-8 第 24 字节处不是字符边界。浮窗控制页对 CPU 和 GPU 来源均直接执行 `[..24]`。进入该页即可能 panic，Release 使用 abort，采样和 USB 随进程终止。[实际状态字符串](../host-agent-rs/src/amd_pawnio.rs#L146) · [绘制第 1395 行](../host-agent-rs/src/desktop_render.rs#L1395) · [Release 配置](../host-agent-rs/Cargo.toml#L46) | 直接交由已有 DirectWrite 裁剪，或按字符边界截断。用普通权限、缺少导出函数、中英文混合设备名覆盖五页绘制。 |
| 6. 窄任务栏会触发无效 clamp 区间 | 当任务栏物理宽度小于像素条物理宽度加 12 px 时，上界可小于 `tb_l + 4`。停靠和拖动两处都会 panic。高 DPI 配合窄显示器、竖向任务栏均可能满足条件。任务栏默认启用。[停靠第 947 行](../host-agent-rs/src/taskbar_pixel.rs#L947) · [拖动第 1269 行](../host-agent-rs/src/taskbar_pixel.rs#L1269) · [默认配置](../host-agent-rs/src/widget_state.rs#L63) | 两条路径共用一个始终有效的区间计算；空间不足时改用紧凑宽度或隐藏。用宽度阈值前后各 1 px、多 DPI、任务栏移边验收。 |
| 7. Studio 恢复固件时实际缺少界面承诺的确认 | 默认可选用列表首个 COM 口，并按文件修改时间选最新的任意 `.bin`。点击后即启动恢复脚本。界面提示在终端确认，但脚本在缺少 SHA 文件时仅警告，随后从地址 0 写入。半成品备份或另一块板的备份都可能被选中。[镜像选择](../host-agent-rs/src/studio_window.rs#L1484) · [端口默认值](../host-agent-rs/src/studio_window.rs#L1579) · [恢复入口](../host-agent-rs/src/studio_window.rs#L1826) · [实际写入前检查](../tools/restore_factory_flash.ps1#L29) | 备份通过长度和摘要校验后再发布为可恢复文件。恢复前显示并确认设备身份、端口、镜像、容量、摘要；必要信息不齐时禁止写入。用替身子进程测试取消、校验不符、无摘要和错选设备。 |
| 8. PawnIO 在 PCI 互斥量不可用时继续读 SMN | 创建或打开 `Global\Access_PCI` 失败会留下空句柄，读取函数在该分支继续调用驱动。上游 SMN 实现分两步访问 PCI 索引和数据端口；与其他监控工具同时访问时会产生竞态。句柄有效但等待超时时，现有代码已正确跳过本轮。[创建第 166 行](../host-agent-rs/src/amd_pawnio.rs#L166) · [读取第 246 行](../host-agent-rs/src/amd_pawnio.rs#L246) · [对应版本的上游模块](https://github.com/namazso/PawnIO.Modules/blob/0.2.11/AMDFamily17.p) | 未持有锁就跳过该项温度读取，并按退避策略重试；独立 MSR 指标可继续更新。用互斥量创建失败、争用、所有者退出三种情形验证。 |

## P2 · 监控准确性与长期恢复

| 问题 | 影响与改动方向 |
| --- | --- |
| FPS 漏掉最需要展示的卡顿 | 更新上一帧时间后直接丢弃大于 500 ms 的间隔，均值低于 10 FPS 也返回 0。使用原始环与统计代码，120 个约 16.67 ms 间隔后追加一次 600 ms 停顿，均值及 1% Low 仍是 **60/60**。保留同一活动流的长帧，单独处理失焦、休眠和跟踪中断；明确当前衡量的是应用 Present 提交间隔，不能据此宣称屏幕实际显示帧率。[间隔筛选](../host-agent-rs/src/etw_fps.rs#L172) · [低速筛选与 1% Low](../host-agent-rs/src/etw_fps.rs#L607) |
| WoW64 事件可能读错字段 | 已核对本机 DXGI 42/55 事件模板，字段顺序为指针、Flags、SyncInterval。解析器固定用 8 字节指针和偏移 8；对按 4 字节指针编码的 42 事件，会把 SyncInterval 当作 Flags，可能将同步间隔为 1 的正常帧全部过滤。按事件头位数、ID、版本和有效长度解码，分别回放 x86/x64 样本。[解码第 218 行](../host-agent-rs/src/etw_fps.rs#L218) · [Microsoft 事件指针宽度说明](https://learn.microsoft.com/en-us/windows/win32/api/tdh/nf-tdh-tdhformatproperty) |
| ETW 资源清理依赖错误的状态，故障不可见 | OpenTrace 成功后创建线程失败会令 available 为 false，stop 直接返回，已获得的 trace 句柄与会话留下。D3D9 启用结果被忽略，来源标签仍同时宣称支持两种 provider。以 RAII 分别持有会话、消费者与线程，区分权限不足、提供程序不可用、消费者退出和无前台帧。[线程初始化](../host-agent-rs/src/etw_fps.rs#L479) · [清理条件](../host-agent-rs/src/etw_fps.rs#L627) · [来源](../host-agent-rs/src/main.rs#L161) |
| GPU 选择及驱动恢复 | AMD 候选显存查询失败时仍以 0 胜过初始值 −1，即使 PM 接口缺失也标记 available；有 AMD 候选就跳过整个 NVML 初始化。混合显卡可长期监视错误设备，NVML 自身也只选 index 0。GPU 重置、设备热插或启动失败后没有重新枚举。按适配器身份、独显属性与有效指标选源，保存稳定标识并允许重选；连续失败后退避重开标准驱动或 DCH 的库。[AMD 选择](../host-agent-rs/src/amd_adl.rs#L160) · [排他初始化](../host-agent-rs/src/main.rs#L145) · [NVML 选择](../host-agent-rs/src/nvml.rs#L86) · [NVIDIA 库位置](https://docs.nvidia.com/deploy/nvml-api/latest/nvml-api-reference.html) |
| 无效、过期和真实零值无法区分 | GPU 读取失败时新建的 Metrics 保留零，CPU 温度或功率读取失败时一直沿用旧值；CPU/RAM 的系统调用失败也报告零。界面、告警和串口仍可持续输出正常格式。内部为每项携带有效性、最近成功时刻和来源，设定失效期限，UI 显示过期状态。物理协议如扩展有效位，应做版本兼容。[采样](../host-agent-rs/src/main.rs#L184) · [沿用旧值](../host-agent-rs/src/amd_pawnio.rs#L285) · [系统计数](../host-agent-rs/src/sys_info.rs#L41) · [NVML 采样](../host-agent-rs/src/nvml.rs#L109) |
| CPU 拓扑与亲和性 | 逻辑数大于等于 4 且为偶数就按 SMT 步长 2 取核；关闭 SMT 会漏核。绑核失败仍把当前核运行的 MSR 计入目标核；首次失败、后续成功时原掩码为 0，退出不恢复。整机超过 64 个逻辑处理器时 GetSystemTimes 仅覆盖调用线程的主组。按 RelationProcessorCore 和可用亲和性枚举，失败则跳过，用作用域守卫恢复并按组汇总。[核心枚举](../host-agent-rs/src/amd_pawnio.rs#L182) · [绑核与恢复](../host-agent-rs/src/amd_pawnio.rs#L345) · [GetSystemTimes 语义](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getsystemtimes) |
| 低采样率下时钟错误，首帧预热无效 | 固定排除大于等于 200 亿的 APERF/MPERF 增量。合法的 0.2 Hz 设置下，满载 4.5 GHz 核 5 秒约计 225 亿，繁忙核心被剔除，全被剔除则回退 P0。初始化又先调用 read_clock_mhz 再设置 active，预热直接返回。按真实经过时间校验，首个差分窗口标记待校准；覆盖 0.2、1、10 Hz 和休眠恢复。[预热](../host-agent-rs/src/amd_pawnio.rs#L196) · [增量门限](../host-agent-rs/src/amd_pawnio.rs#L373) |
| 串口控制意图丢失，探测耗时不符预期 | 断连时直接清空页面和亮度，发送失败时 `drain(..)` 的余项也一并丢弃。重连只继续发送 Metrics，本地和设备可长期不一致。自动探测的 220 ms 是外层截止时间，首次 80 ms 读取为空即放弃，逐字节读取还会丢失跨超时的半行；指定端口则只以打开成功认定已连接。按设备会话保留最后的本地期望值，优先级明确后重发；分块读取保留跨块帧，区分端口已打开和协议已验证。[丢弃命令](../host-agent-rs/src/main.rs#L473) · [握手](../host-agent-rs/src/serial_link.rs#L205) |
| 维护子进程与采集器的端口交接有竞争 | Studio 异步发送 PauseUsb(90) 后立即启动工具，未等端口释放。脚本估算 16 MB 备份约 3–4 分钟；90 秒后监控端已可再探测，可能在工具重开端口的间隙争用。外层 PowerShell 使用 -NoExit，启动成功只表示终端已创建。增加释放确认，并由实际设备操作结束或取消归还端口；备份、恢复、刷写共用这条路径。[调用](../host-agent-rs/src/studio_window.rs#L1802) · [子进程](../host-agent-rs/src/studio_window.rs#L1461) · [备份工期](../tools/backup_factory_flash.ps1#L61) |
| 配置保存与窗口退出 | 浮窗关闭时，每次亮度变化会在采样 worker 同步读配置、再读、写临时文件并重命名。Studio 滑块会连续触发；多个线程分别 load、改一个字段再 save 整组字段，进程内锁没有覆盖整个读改写事务。重命名失败后直接写原文件又失去原子性。UI 线程退出仅收异步消息，主线程只 join worker。以单一配置快照按字段合并、防抖写盘，在退出协议中确认最终写入；保留最近成功版本。[隐藏浮窗设置](../host-agent-rs/src/desktop_widget.rs#L177) · [保存](../host-agent-rs/src/widget_state.rs#L203) · [进程退出](../host-agent-rs/src/main.rs#L591) |
| UI 生命周期和历史时间轴 | 桌面与 Studio 在 WM_DESTROY 和线程尾部分别无条件清空 HWND，快速重开可能被旧线程抹掉新窗口句柄。Studio 创建画刷失败也能留下有 target、无 brush 的状态，后续绘制持续空白。浮窗唤醒时重置 last_tick，历史累计又只计动画 dt，恒定输入时实际经过的 1 秒可能仅计 5 ms。用代际或条件清理 HWND，成对创建渲染资源；历史按采样时间戳推进，与动画计时分开。[窗口销毁](../host-agent-rs/src/desktop_widget.rs#L1005) · [线程尾部](../host-agent-rs/src/desktop_widget.rs#L1146) · [Studio target](../host-agent-rs/src/studio_window.rs#L345) · [计时重置](../host-agent-rs/src/desktop_widget.rs#L389) · [历史累积](../host-agent-rs/src/widget_state.rs#L431) |
| CLI、固件在线判定及自启恢复 | `--hz NaN` 可通过 f64 解析与 clamp，构造 Duration 时会 panic。合法最低频率 0.2 Hz 又正好等于固件 5 s 离线阈值，调度迟到足够久即可短暂离线。自启脚本设置失败重试三次，托盘/Studio 同名任务会用 -Force 注册且不设置重试；本机任务实读 RestartCount 为 0。Studio 仅凭任务可查询报告启用。分别校验有限数、为心跳留余量、统一注册并读回 Enabled、Action、RunLevel 与 RestartCount。[参数](../host-agent-rs/src/main.rs#L80) · [固件超时](../firmware/main/core/telemetry_store.c#L169) · [脚本](../host-agent-rs/scripts/install_autostart.ps1#L16) · [界面注册](../host-agent-rs/src/tray.rs#L345) · [状态判定](../host-agent-rs/src/studio_window.rs#L1452) |

两个入口还有独立的时序问题。提权重启仅向新实例传 `--relaunch`，会丢失指定端口、采样频率等参数。新实例等待互斥量的上限约 2.4 秒，旧实例遇到慢串口或退出延迟时，两端可能先后退出。应传递有效配置，以旧实例完成释放、新实例确认就绪作为交接条件。FPS 前台 PID 也只在采样时刷新，0.2 Hz 下切游戏后可能近 5 秒才允许新进程的事件进入；`--once` 预热 600 ms 又短于 1 秒的 ETW 定时刷新周期，首帧 FPS 不保证就绪。应分别显示待校准、过期、不可用，并记录事件产生到样本发布的实际年龄。[重启参数](../host-agent-rs/src/tray.rs#L314) · [互斥量等待](../host-agent-rs/src/main.rs#L245) · [前台刷新](../host-agent-rs/src/etw_fps.rs#L533) · [单次采集](../host-agent-rs/src/main.rs#L217)

## 性能优化顺序

1. **先隔离慢 I/O 并测数据年龄。** 当前将发布时刻、驱动调用、USB 探测和传输串在一个循环。给采样开始、完成、UI 接收、串口写完成分别打单调时钟戳，记录 P50/P95/P99、最老数据年龄和错过的周期。写完成只代表宿主侧进度；测设备显示延迟需要固件回执或对时。采用绝对期限推进，过期周期直接跳过，避免恢复后补发陈旧帧。[调度](../host-agent-rs/src/main.rs#L494)
2. **减少无效重绘和辅助进程。** Studio 每 250 ms 使整窗失效，诊断或固件标签每 12 个 tick 会发起含目录扫描和 `schtasks /Query` 的后台刷新，最小化也无门控。如果每次及时完成，每小时约可启动 1,200 个查询进程。本机独立执行等价查询 7 次，墙钟中位 10.89 ms；这是单次子进程查询耗时。按可见性、采样代际和实际配置变化刷脏区；任务状态在打开或用户修改后查询，设备清单随变更或人工刷新。[Studio 定时器](../host-agent-rs/src/studio_window.rs#L1995) · [清单](../host-agent-rs/src/studio_window.rs#L1479)
3. **优化浮窗先看绘制调用与栈。** 一次实测中浮窗线程已占全进程 CPU 时间的 38.7%。当前每帧清空并绘整页，静态文字同样重复转 UTF-16，并与动态读数一起提交。先记录每页绘制次数、像素面积和帧耗时，缓存静态标签或几何，量化变化后才重绘。任务栏已有 DIB 复用和渲染键，可保留；停用后仍常驻线程及 1 s 定时器，可按可见性关闭。[浮窗全页清屏](../host-agent-rs/src/desktop_render.rs#L223) · [文本分配](../host-agent-rs/src/desktop_render.rs#L385) · [任务栏渲染键](../host-agent-rs/src/taskbar_pixel.rs#L973) · [定时器](../host-agent-rs/src/taskbar_pixel.rs#L1643)
4. **按指标成本取样。** 对 N 个目标核心，成功的常规一轮执行 `2N+2` 次同步 PawnIO 读取和 `N+2` 次亲和性设置调用。N=32、10 Hz 时分别为 660 和 340 次/秒，回退读取与互斥等待另计。这是源码调用数；需在目标设备测每类调用的时间分布。CPU/RAM、温度、功率、逐核频率可分别定频；传输 10 Hz 不必强制每项也采 10 Hz。演示启动目前仍初始化真实硬件与 ETW，可以按使用需求延迟初始化。[逐核循环](../host-agent-rs/src/amd_pawnio.rs#L345) · [演示分支](../host-agent-rs/src/main.rs#L180)
5. **ETW 先减少进入消费者的事件，再考虑统计开销。** 两个 provider 按信息级别订阅，无事件 ID 过滤；前台进程和事件类型到了回调才筛。操作系统会调整缓冲数量，源注释的 1 MiB 上限与本机实际 2 MiB 不符。先测事件率、缓冲丢失数和样本年龄，再验证 provider 端事件 ID 过滤。1 s 批量刷新适合省唤醒，却会引入可见延迟；按实测分位数设定延迟目标。固定环、只在前台变化时查询进程名、排序前释放锁均应保留。[会话参数](../host-agent-rs/src/etw_fps.rs#L269) · [订阅](../host-agent-rs/src/etw_fps.rs#L419) · [释放锁](../host-agent-rs/src/etw_fps.rs#L605) · [Windows 缓冲规则](https://learn.microsoft.com/en-us/windows/win32/api/evntrace/ns-evntrace-event_trace_properties)
6. **用私有提交和缺页评价窗口关闭。** 每次创建工厂都 LoadLibraryW，成功或失败路径都没有配对释放，会累加同一 DLL 的加载引用。关闭窗口时又要求 Windows 尽量清空整个进程的工作集，可能推迟成本至下一次采样或绘制。缓存一份模块句柄与导出，或保证 COM 对象先于模块销毁；取消常规全进程裁剪，测开关窗口后的 Private Bytes、缺页数和首帧延迟。DLL 引用增加本身不能推导出每次重开都会重新映射整库。[加载与裁剪](../host-agent-rs/src/d2d_loader.rs#L33) · [Microsoft 工作集语义](https://learn.microsoft.com/en-us/windows/win32/api/memoryapi/nf-memoryapi-setprocessworkingsetsize)

Release 目前用 `opt-level="z"`、LTO 和单代码生成单元。成品体积已小；只有在相同工作负载下比较 `z`、`2`、`3` 的体积、进程 CPU 时间和采样 P99 后，才值得改发布配置。串口 XOR、固定 14 字段编码和少量 Arc 引用不应排在阻塞 I/O、全页重绘或逐核驱动调用之前。[Release 配置](../host-agent-rs/Cargo.toml#L42)

## 修复验收

以下为建议场景和判据，尚未作为产品验收执行。可先在同一提交、同一硬件和显示设置下记录基线，再逐项复测。

| 阶段 | 场景 | 判据 |
| --- | --- | --- |
| 首批回归 | 两种 ETW 时间域、同权限诊断并发、32/64 位事件、600 ms 长帧、丢帧与停帧；UTF-8 状态、窄任务栏、NaN 输入 | 诊断期间常驻会话连续；停帧在规定期限内失效，长帧进入统计；边界输入不终止进程。 |
| 串口与维护 | 无设备、多个慢端口、部分写入、背压、反复拔插、90 秒以上维护、校验失败或用户取消 | 采样和退出有独立期限；重连只应用最后期望状态；维护期间端口有唯一所有者；未确认或校验失败时不启动写入。 |
| 同机性能 | 仅托盘、任务栏、五种浮窗页面、Studio 前台/最小化分别测试；覆盖 0.2/1/10 Hz、无游戏及 60/240/高帧率负载 | 分场景记录单位时间进程 CPU、工作集、私有提交、GDI/USER、子进程数、采样/显示 P95 与 P99、ETW 丢事件。逐项记录改动前后差值及重复运行离散度。 |
| 长时间运行 | 24–72 h，反复开关窗口、Explorer 重启、睡眠恢复、驱动重置、混合显卡、SMT 开关及受限亲和性 | 预热后句柄、线程和私有提交无持续上升；采样源可重建或明确报过期；任务退出、重启及配置恢复结果可查。 |

当前能够确认的是构建一致性、一次可见窗口场景的运行成本，以及上述源码和离线序列中的故障。真实 USB/刷写、NVIDIA/混合显卡、高帧率游戏和多日稳定性仍待实机验证。
