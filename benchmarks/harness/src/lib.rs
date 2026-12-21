//! Measurement and scenario data shared by every framework's benchmark app.
//!
//! The app calls [`init`] first thing in `main`, then [`tick`] once per frame
//! it produces. The harness samples wall time and process CPU time at every
//! tick, writes one JSON report when the measurement window closes, and exits
//! the process.

use std::fmt::Write as _;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub mod scene;

/// Logical window size every app opens.
pub const WINDOW_WIDTH: f32 = 1280.0;
pub const WINDOW_HEIGHT: f32 = 800.0;

#[derive(Debug, Clone)]
pub struct Config {
    pub framework: &'static str,
    /// `min`, `medium`, `idle`, `list`, `partial`, `text-layout`,
    /// `text-recolor` or `anim`.
    pub scenario: String,
    /// Scenario size; 0 means the scenario's default.
    pub n: usize,
    /// `full` or `virtual` for `list`; empty otherwise.
    pub variant: String,
    /// Length of the measurement window.
    pub seconds: f64,
    /// Frames produced before the measurement window opens.
    pub warmup_frames: u64,
}

pub struct Tick {
    /// Index of the frame about to be produced, counted from 0.
    pub frame: u64,
}

struct Recorder {
    spawn_ns: Option<u128>,
    main_epoch_ns: u128,
    first_tick_ms: Option<f64>,
    second_tick_ms: Option<f64>,
    cpu_at_second_tick_ms: f64,
    footprint_at_second_tick_mb: f64,
    measure_from: Option<Instant>,
    samples: Vec<(Instant, u64)>,
    footprint_at_start_mb: f64,
    counters_at_start: Counters,
}

static CONFIG: OnceLock<Config> = OnceLock::new();
static RECORDER: Mutex<Option<Recorder>> = Mutex::new(None);
static FRAMES: AtomicU64 = AtomicU64::new(0);

fn epoch_ns() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos()
}

/// CPU time of every thread of this process, in nanoseconds.
pub fn process_cpu_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

/// CPU consumed by the calling thread, when the host exposes this clock.
pub fn thread_cpu_ns() -> Option<u64> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let rc = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
        return (rc == 0).then(|| ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64);
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    None
}

/// Work counters of the process since it started. CPU time says how long
/// the work took on whichever cores ran it; instructions say how much work
/// there was.
#[derive(Clone, Copy, Default)]
struct Counters {
    /// CPU time on every core, in the kernel's time units.
    cpu_ticks: u64,
    /// The part of `cpu_ticks` spent on performance cores.
    performance_ticks: u64,
    instructions: u64,
    cycles: u64,
    energy_nj: u64,
}

struct Usage {
    footprint_mb: f64,
    peak_footprint_mb: f64,
    wakeups: u64,
    counters: Counters,
}

/// `rusage_info_v6` of `<sys/resource.h>`, which `libc` does not declare.
#[cfg(target_os = "macos")]
#[repr(C)]
struct RusageInfoV6 {
    uuid: [u8; 16],
    user_time: u64,
    system_time: u64,
    pkg_idle_wkups: u64,
    interrupt_wkups: u64,
    pageins: u64,
    wired_size: u64,
    resident_size: u64,
    phys_footprint: u64,
    proc_start_abstime: u64,
    proc_exit_abstime: u64,
    child: [u64; 6],
    diskio: [u64; 2],
    cpu_time_qos: [u64; 7],
    billed_system_time: u64,
    serviced_system_time: u64,
    logical_writes: u64,
    lifetime_max_phys_footprint: u64,
    instructions: u64,
    cycles: u64,
    billed_energy: u64,
    serviced_energy: u64,
    interval_max_phys_footprint: u64,
    runnable_time: u64,
    flags: u64,
    user_ptime: u64,
    system_ptime: u64,
    pinstructions: u64,
    pcycles: u64,
    energy_nj: u64,
    penergy_nj: u64,
    secure_time_in_system: u64,
    secure_ptime_in_system: u64,
    reserved: [u64; 12],
}

#[cfg(target_os = "macos")]
fn usage() -> Usage {
    const RUSAGE_INFO_V6: libc::c_int = 6;
    let mut info: RusageInfoV6 = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        libc::proc_pid_rusage(
            libc::getpid(),
            RUSAGE_INFO_V6,
            &mut info as *mut _ as *mut libc::rusage_info_t,
        )
    };
    assert_eq!(rc, 0, "proc_pid_rusage");
    Usage {
        footprint_mb: info.phys_footprint as f64 / 1e6,
        peak_footprint_mb: info.lifetime_max_phys_footprint as f64 / 1e6,
        wakeups: info.pkg_idle_wkups + info.interrupt_wkups,
        counters: Counters {
            cpu_ticks: info.user_time + info.system_time,
            performance_ticks: info.user_ptime + info.system_ptime,
            instructions: info.instructions,
            cycles: info.cycles,
            energy_nj: info.energy_nj,
        },
    }
}

#[cfg(not(target_os = "macos"))]
fn usage() -> Usage {
    Usage {
        footprint_mb: 0.0,
        peak_footprint_mb: 0.0,
        wakeups: 0,
        counters: Counters::default(),
    }
}

/// Instructions retired and cycles spent by the whole process since it
/// started; zero where the platform does not report them.
pub fn process_work() -> (u64, u64) {
    let counters = usage().counters;
    (counters.instructions, counters.cycles)
}

/// Parse the command line and environment. Call first thing in `main`.
///
/// Usage: `<bin> <scenario> [--n N] [--variant V]`, with `BENCH_SECONDS`,
/// `BENCH_WARMUP`, `BENCH_OUT` and `BENCH_SPAWN_NS` in the environment.
pub fn init(framework: &'static str) -> &'static Config {
    let main_epoch_ns = epoch_ns();
    let args: Vec<String> = std::env::args().collect();
    let scenario = args.get(1).cloned().unwrap_or_else(|| "min".into());
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1).cloned())
    };
    let env = |name: &str| std::env::var(name).ok();
    let n = flag("--n").map(|v| v.parse().expect("--n")).unwrap_or(0);
    let config = Config {
        framework,
        n: if n == 0 { scene::default_n(&scenario) } else { n },
        scenario,
        variant: flag("--variant").unwrap_or_default(),
        seconds: env("BENCH_SECONDS")
            .map(|v| v.parse().expect("BENCH_SECONDS"))
            .unwrap_or(8.0),
        warmup_frames: env("BENCH_WARMUP")
            .map(|v| v.parse().expect("BENCH_WARMUP"))
            .unwrap_or(120),
    };
    *RECORDER.lock().unwrap() = Some(Recorder {
        spawn_ns: env("BENCH_SPAWN_NS").map(|v| v.parse().expect("BENCH_SPAWN_NS")),
        main_epoch_ns,
        first_tick_ms: None,
        second_tick_ms: None,
        cpu_at_second_tick_ms: 0.0,
        footprint_at_second_tick_mb: 0.0,
        measure_from: None,
        samples: Vec::with_capacity(4096),
        footprint_at_start_mb: 0.0,
        counters_at_start: Counters::default(),
    });
    CONFIG.set(config).expect("init called once");
    let config = CONFIG.get().unwrap();
    if config.scenario == "idle" {
        idle_watch();
    }
    config
}

pub fn config() -> &'static Config {
    CONFIG.get().expect("init first")
}

/// Record one frame. Call exactly once per frame, where the framework starts
/// producing it and before the app changes any state for it. Exits the
/// process once the measurement window has closed.
pub fn tick() -> Tick {
    tick_with_observer(|_, _| {}, || None)
}

/// Observe exactly the same boundaries as the measured tick-to-tick intervals.
/// Warmup ticks are excluded. On the closing tick, collect an optional JSON
/// object with diagnostic results after the memory sample.
pub fn tick_with_observer(
    observe: impl FnOnce(Instant, u64),
    finish: impl FnOnce() -> Option<String>,
) -> Tick {
    let now = Instant::now();
    let cpu = process_cpu_ns();
    let frame = FRAMES.fetch_add(1, Ordering::Relaxed);
    let config = config();
    if config.scenario == "idle" {
        return Tick { frame };
    }
    let mut guard = RECORDER.lock().unwrap();
    let rec = guard.as_mut().expect("init first");
    let since_spawn = |rec: &Recorder| {
        let origin = rec.spawn_ns.unwrap_or(rec.main_epoch_ns);
        (epoch_ns().saturating_sub(origin)) as f64 / 1e6
    };
    match frame {
        0 => rec.first_tick_ms = Some(since_spawn(rec)),
        1 => {
            rec.second_tick_ms = Some(since_spawn(rec));
            rec.cpu_at_second_tick_ms = cpu as f64 / 1e6;
            rec.footprint_at_second_tick_mb = usage().footprint_mb;
        }
        _ => {}
    }
    if frame >= config.warmup_frames {
        observe(now, cpu);
        if rec.measure_from.is_none() {
            rec.measure_from = Some(now);
            let usage = usage();
            rec.footprint_at_start_mb = usage.footprint_mb;
            rec.counters_at_start = usage.counters;
        }
        rec.samples.push((now, cpu));
        if now - rec.measure_from.unwrap() >= Duration::from_secs_f64(config.seconds) {
            let mut report = frame_report(config, rec);
            if let Some(profile) = finish() {
                report.pop();
                let _ = write!(report, ",\"profile\":{profile}}}");
            }
            write_report(&report);
            std::process::exit(0);
        }
    }
    Tick { frame }
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = ((sorted.len() as f64) * p).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn frame_report(config: &Config, rec: &Recorder) -> String {
    let mut intervals = Vec::with_capacity(rec.samples.len());
    let mut cpus = Vec::with_capacity(rec.samples.len());
    for pair in rec.samples.windows(2) {
        intervals.push((pair[1].0 - pair[0].0).as_secs_f64() * 1000.0);
        cpus.push((pair[1].1 - pair[0].1) as f64 / 1e6);
    }
    let frames = intervals.len();
    let wall_s = intervals.iter().sum::<f64>() / 1000.0;
    let cpu_total_ms = cpus.iter().sum::<f64>();
    intervals.sort_by(f64::total_cmp);
    cpus.sort_by(f64::total_cmp);
    let period = percentile(&intervals, 0.5);
    let late = intervals.iter().filter(|i| **i > period * 1.5).count();
    let usage = usage();
    // The counters span the same frames as the samples, give or take the
    // few microseconds between a tick's clock read and its counter read.
    let (from, to) = (rec.counters_at_start, usage.counters);
    let per_frame = |a: u64, b: u64| b.saturating_sub(a) as f64 / frames.max(1) as f64;
    let cpu_ticks = to.cpu_ticks.saturating_sub(from.cpu_ticks);
    let performance_ticks = to.performance_ticks.saturating_sub(from.performance_ticks);
    let mut out = header(config, rec);
    let _ = write!(
        out,
        "\"instructions_per_frame\":{:.0},\"cycles_per_frame\":{:.0},\
         \"performance_core_percent\":{:.1},\"energy_uj_per_frame\":{:.1},",
        per_frame(from.instructions, to.instructions),
        per_frame(from.cycles, to.cycles),
        100.0 * performance_ticks as f64 / cpu_ticks.max(1) as f64,
        per_frame(from.energy_nj, to.energy_nj) / 1e3,
    );
    let _ = write!(
        out,
        "\"frames\":{frames},\"wall_s\":{wall_s:.4},\"fps\":{:.2},\
         \"cpu_ms_mean\":{:.4},\"cpu_ms_p50\":{:.4},\"cpu_ms_p95\":{:.4},\"cpu_ms_p99\":{:.4},\
         \"cpu_percent\":{:.2},\
         \"interval_ms_p50\":{:.4},\"interval_ms_p95\":{:.4},\"interval_ms_p99\":{:.4},\
         \"interval_ms_max\":{:.4},\"late_frames\":{late},\
         \"footprint_start_mb\":{:.2},\"footprint_mb\":{:.2},\"peak_footprint_mb\":{:.2},\
         \"heap_mb\":{:.2}}}",
        frames as f64 / wall_s.max(1e-9),
        cpu_total_ms / frames.max(1) as f64,
        percentile(&cpus, 0.5),
        percentile(&cpus, 0.95),
        percentile(&cpus, 0.99),
        cpu_total_ms / (wall_s * 10.0).max(1e-9),
        period,
        percentile(&intervals, 0.95),
        percentile(&intervals, 0.99),
        intervals.last().copied().unwrap_or(0.0),
        rec.footprint_at_start_mb,
        usage.footprint_mb,
        usage.peak_footprint_mb,
        heap_in_use_mb(),
    );
    out
}

fn header(config: &Config, rec: &Recorder) -> String {
    let mut out = String::new();
    let launch_ms = rec
        .spawn_ns
        .map(|spawn| (rec.main_epoch_ns.saturating_sub(spawn)) as f64 / 1e6);
    let _ = write!(
        out,
        "{{\"framework\":\"{}\",\"scenario\":\"{}\",\"n\":{},\"variant\":\"{}\",\
         \"from_spawn\":{},\"main_ms\":{:.3},\"first_tick_ms\":{:.3},\"second_tick_ms\":{:.3},\
         \"cpu_to_second_tick_ms\":{:.3},\"footprint_second_tick_mb\":{:.2},",
        config.framework,
        config.scenario,
        config.n,
        config.variant,
        rec.spawn_ns.is_some(),
        launch_ms.unwrap_or(0.0),
        rec.first_tick_ms.unwrap_or(0.0),
        rec.second_tick_ms.unwrap_or(0.0),
        rec.cpu_at_second_tick_ms,
        rec.footprint_at_second_tick_mb,
    );
    out
}

fn write_report(report: &str) {
    match std::env::var("BENCH_OUT") {
        Ok(path) => std::fs::write(path, report).expect("write BENCH_OUT"),
        Err(_) => println!("{report}"),
    }
}

/// Watch an app that is expected to sit still: let it settle, then compare
/// CPU time, wakeups and frames produced across the measurement window.
fn idle_watch() {
    std::thread::spawn(|| {
        let config = config();
        std::thread::sleep(Duration::from_secs(3));
        let (cpu0, usage0, frames0) = (process_cpu_ns(), usage(), FRAMES.load(Ordering::Relaxed));
        let started = Instant::now();
        std::thread::sleep(Duration::from_secs_f64(config.seconds));
        let wall_s = started.elapsed().as_secs_f64();
        let (cpu1, usage1, frames1) = (process_cpu_ns(), usage(), FRAMES.load(Ordering::Relaxed));
        let cpu_ms = (cpu1 - cpu0) as f64 / 1e6;
        let guard = RECORDER.lock().unwrap();
        let mut out = header(config, guard.as_ref().unwrap());
        let _ = write!(
            out,
            "\"wall_s\":{wall_s:.4},\"idle_cpu_ms\":{cpu_ms:.4},\"cpu_percent\":{:.4},\
             \"wakeups_per_s\":{:.2},\"idle_frames\":{},\
             \"footprint_mb\":{:.2},\"peak_footprint_mb\":{:.2},\"heap_mb\":{:.2}}}",
            cpu_ms / (wall_s * 10.0),
            (usage1.wakeups - usage0.wakeups) as f64 / wall_s,
            frames1 - frames0,
            usage1.footprint_mb,
            usage1.peak_footprint_mb,
            heap_in_use_mb(),
        );
        write_report(&out);
        std::process::exit(0);
    });
}

#[cfg(target_os = "macos")]
fn heap_in_use_mb() -> f64 {
    #[repr(C)]
    #[derive(Default)]
    struct MallocStatistics {
        blocks_in_use: u32,
        size_in_use: usize,
        max_size_in_use: usize,
        size_allocated: usize,
    }
    unsafe extern "C" {
        fn malloc_zone_statistics(zone: *mut std::ffi::c_void, stats: *mut MallocStatistics);
    }
    let mut stats = MallocStatistics::default();
    unsafe { malloc_zone_statistics(std::ptr::null_mut(), &mut stats) };
    stats.size_in_use as f64 / 1e6
}

#[cfg(not(target_os = "macos"))]
fn heap_in_use_mb() -> f64 {
    0.0
}
