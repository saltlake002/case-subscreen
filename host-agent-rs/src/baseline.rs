//! Opt-in measurement only. No allocator hook or benchmark code in the Agent.
use super::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::io::{BufWriter, Write};

struct CountingSystem;

thread_local! {
    // Counts only the current thread's Rust allocations, excluding DLL internals.
    static ALLOCS: Cell<u64> = const { Cell::new(0) };
}

fn count() {
    let _ = ALLOCS.try_with(|c| c.set(c.get().wrapping_add(1)));
}

#[global_allocator]
static ALLOCATOR: CountingSystem = CountingSystem;

// SAFETY: forward each allocation and its original pointer/layout to System.
// The counter uses constant-initialized TLS and doesn't allocate.
unsafe impl GlobalAlloc for CountingSystem {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        System.alloc(layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        System.alloc_zeroed(layout)
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        System.realloc(p, layout, size)
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        System.dealloc(p, layout)
    }
}

fn measure<T>(f: impl FnOnce() -> T) -> (T, u128, u64) {
    let before = ALLOCS.with(Cell::get);
    let start = Instant::now();
    let result = std::hint::black_box(f());
    let ns = start.elapsed().as_nanos();
    (result, ns, ALLOCS.with(Cell::get) - before)
}

#[test]
#[ignore = "Real local hardware, elevated Release test only, 61 seconds"]
fn readers() {
    assert!(sys_info::is_elevated(), "PawnIO requires elevation");
    let path = env::temp_dir().join(format!("monolith-readers-{}.csv", std::process::id()));
    println!("{}", path.display());
    let mut log = BufWriter::new(std::fs::File::create_new(path).unwrap());
    let mut cpu = AmdPawnIoReader::new();
    let gpu = AmdAdlReader::new();
    let mut etw = EtwFpsMonitor::new(true); // separate diagnostic session
    let mut sys = SysInfoReader::new();
    println!("{} / {} / {}", cpu.status, gpu.gpu_name, etw.source);
    assert!(gpu.available && etw.available);
    writeln!(log, "tick,pawn_ns,pawn_alloc,adl_ns,adl_alloc,etw_ns,etw_alloc,host_ns,host_alloc,encode_ns,encode_alloc,cpu_ok,gpu_ok,fps").unwrap();
    let start = Instant::now();
    for tick in 0..=61 {
        thread::sleep(Duration::from_secs(tick).saturating_sub(start.elapsed()));
        let mut m = Metrics::missing();
        let (hw, a, ac) = measure(|| cpu.sample());
        let (_, b, bc) = measure(|| gpu.read(&mut m));
        let ((fps, low), c, cc) = measure(|| etw.sample_fps());
        let ((usage, ram), d, dc) = measure(|| (sys.read_cpu_usage(), sys.read_ram_gb()));
        (m.cpu_usage, m.ram_used_gb, m.ram_total_gb) = (usage, ram.0, ram.1);
        (m.cpu_temp, m.cpu_power_w, m.cpu_clock_mhz) = (hw.temp_c, hw.power_w, hw.clock_mhz);
        (m.fps, m.fps_1p_low) = (fps, low);
        let (_, e, ec) = measure(|| Arc::<str>::from(m.encode_frame()));
        if tick >= 2 {
            let cpu_ok = hw.temp_c.is_finite() && hw.power_w.is_finite() && hw.clock_mhz.is_finite();
            let gpu_ok = m.gpu_temp.is_finite() && m.gpu_usage.is_finite() && m.gpu_power_w.is_finite();
            writeln!(log, "{tick},{a},{ac},{b},{bc},{c},{cc},{d},{dc},{e},{ec},{cpu_ok},{gpu_ok},{fps}").unwrap();
            assert!(cpu_ok && gpu_ok && fps.is_finite(), "missing sensor data");
        }
    }
    log.flush().unwrap();
}
