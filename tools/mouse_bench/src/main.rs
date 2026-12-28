#[cfg(windows)]
mod imp {
    use std::io::{BufRead, BufReader, Write};
    use std::mem;
    use std::path::Path;
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{FILETIME, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes, Sleep};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::Input::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const BENCH_SECS: u64 = 6;
    const POLL_MS: u32 = 2;
    const BACKEND_NAMES: [&str; 3] = [
        "WH_MOUSE_LL (early return on WM_MOUSEMOVE)",
        "Raw Input via DispatchMessage → wnd_proc",
        "Raw Input direct in msg loop + stack buffer",
    ];

    static AUTO_ENABLED: AtomicBool = AtomicBool::new(false);
    static STIM_HZ: AtomicU32 = AtomicU32::new(100);
    static EVENT_COUNT: AtomicU64 = AtomicU64::new(0);

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Args {
        auto: bool,
        hz: u32,
        json: bool,
        only: Option<usize>,
        sequential: bool,
        worker: Option<usize>,
        help: bool,
    }

    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    struct RunStats {
        cpu: Duration,
        wall: Duration,
        events: u64,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BenchResult {
        name: String,
        outcome: Result<RunStats, String>,
    }

    fn filetime_to_u64(ft: &FILETIME) -> u64 {
        (ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64
    }

    fn thread_cpu_time() -> Result<Duration, String> {
        unsafe {
            let ft = || FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            };
            let (mut c, mut e, mut k, mut u) = (ft(), ft(), ft(), ft());
            if GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u) != 0 {
                Ok(Duration::from_nanos(
                    (filetime_to_u64(&k) + filetime_to_u64(&u)) * 100,
                ))
            } else {
                Err(format!(
                    "GetThreadTimes failed: {}",
                    std::io::Error::last_os_error()
                ))
            }
        }
    }

    unsafe fn send_mouse_event() {
        let mut input: INPUT = mem::zeroed();
        input.r#type = INPUT_MOUSE;
        input.Anonymous.mi = MOUSEINPUT {
            dx: 1,
            dy: 0,
            mouseData: 0,
            dwFlags: MOUSEEVENTF_MOVE,
            time: 0,
            dwExtraInfo: 0,
        };
        SendInput(1, &input, mem::size_of::<INPUT>() as i32);
    }

    fn us_per_s(cpu: Duration, wall: Duration) -> f64 {
        let wall_s = wall.as_secs_f64();
        if wall_s <= 0.0 {
            0.0
        } else {
            cpu.as_secs_f64() * 1_000_000.0 / wall_s
        }
    }

    fn msg_loop(process_msg: unsafe fn(&MSG)) -> Result<RunStats, String> {
        unsafe {
            // Drain stale WM_QUIT from previous benchmark runs.
            let mut msg = mem::zeroed();
            while PeekMessageA(&mut msg, null_mut(), WM_QUIT, WM_QUIT, PM_REMOVE) != 0 {}

            let wall_start = Instant::now();
            let cpu_start = thread_cpu_time()?;
            let stim_hz = STIM_HZ.load(Ordering::Relaxed).max(1);
            let stim_interval = Duration::from_nanos(1_000_000_000 / stim_hz as u64);
            let mut last_stim = Instant::now();
            let mut quit = false;
            loop {
                while PeekMessageA(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_QUIT {
                        quit = true;
                        break;
                    }
                    process_msg(&msg);
                }
                if quit {
                    break;
                }
                if wall_start.elapsed() >= Duration::from_secs(BENCH_SECS) {
                    break;
                }
                if AUTO_ENABLED.load(Ordering::Relaxed) && last_stim.elapsed() >= stim_interval {
                    send_mouse_event();
                    last_stim = Instant::now();
                }
                // Yield to OS — avoids busy-wait while still checking for messages
                // frequently. The hook / raw input callbacks are triggered inside PeekMessageA.
                Sleep(POLL_MS);
            }
            let cpu = thread_cpu_time()?
                .checked_sub(cpu_start)
                .ok_or_else(|| "thread CPU time went backwards".to_string())?;
            Ok(RunStats {
                cpu,
                wall: wall_start.elapsed(),
                events: EVENT_COUNT.load(Ordering::Relaxed),
            })
        }
    }

    // ── Approach 1: WH_MOUSE_LL hook ──────────────────────────────────────────

    unsafe extern "system" fn hook_cb(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && wparam as u32 == WM_MOUSEMOVE {
            EVENT_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        CallNextHookEx(null_mut(), code, wparam, lparam)
    }

    unsafe fn process_noop(_msg: &MSG) {}

    fn run_wh_mouse_ll(mut on_ready: impl FnMut()) -> Result<RunStats, String> {
        unsafe {
            EVENT_COUNT.store(0, Ordering::Relaxed);
            let hook = SetWindowsHookExA(WH_MOUSE_LL, Some(hook_cb), null_mut(), 0);
            if hook.is_null() {
                return Err(format!(
                    "SetWindowsHookExA failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            on_ready();
            let result = msg_loop(process_noop);
            UnhookWindowsHookEx(hook);
            result
        }
    }

    // ── Approach 2: Raw Input via DispatchMessage → wnd_proc ──────────────────

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_INPUT {
            if let Some(raw) = flowdesk_rawinput::read_raw_input(lparam) {
                if raw.header.dwType == RIM_TYPEMOUSE {
                    let _ = raw.data.mouse.Anonymous.Anonymous.usButtonFlags;
                    EVENT_COUNT.fetch_add(1, Ordering::Relaxed);
                }
            }
            // Windows releases the Raw Input buffer in DefWindowProc; skipping
            // this leaks input buffers under sustained mouse movement.
            return DefWindowProcA(hwnd, msg, wparam, lparam);
        }
        DefWindowProcA(hwnd, msg, wparam, lparam)
    }

    unsafe fn dispatch_message(msg: &MSG) {
        TranslateMessage(msg);
        DispatchMessageA(msg);
    }

    fn run_rawinput_wndproc(mut on_ready: impl FnMut()) -> Result<RunStats, String> {
        unsafe {
            EVENT_COUNT.store(0, Ordering::Relaxed);
            let hwnd = flowdesk_rawinput::create_message_window(c"BenchWndProc", Some(wnd_proc))?;
            if !flowdesk_rawinput::register_raw_input_device(hwnd, 0x01, 0x02, RIDEV_INPUTSINK) {
                let err = format!(
                    "RegisterRawInputDevices failed: {}",
                    std::io::Error::last_os_error()
                );
                DestroyWindow(hwnd);
                return Err(err);
            }
            on_ready();
            let result = msg_loop(dispatch_message);
            unregister_raw_input_device(0x01, 0x02);
            DestroyWindow(hwnd);
            result
        }
    }

    // ── Approach 3: Raw Input directly in message loop ────────────────────────

    unsafe fn process_raw_input(lparam: LPARAM) {
        if let Some(raw) = flowdesk_rawinput::read_raw_input(lparam) {
            if raw.header.dwType == RIM_TYPEMOUSE {
                let _ = raw.data.mouse.Anonymous.Anonymous.usButtonFlags;
                EVENT_COUNT.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    unsafe fn handle_direct_message(msg: &MSG) {
        if msg.message == WM_INPUT {
            process_raw_input(msg.lParam);
            DefWindowProcA(msg.hwnd, msg.message, msg.wParam, msg.lParam);
        } else {
            TranslateMessage(msg);
            DispatchMessageA(msg);
        }
    }

    fn run_rawinput_direct(mut on_ready: impl FnMut()) -> Result<RunStats, String> {
        unsafe {
            EVENT_COUNT.store(0, Ordering::Relaxed);
            let hwnd =
                flowdesk_rawinput::create_message_window(c"BenchDirect", Some(DefWindowProcA))?;
            if !flowdesk_rawinput::register_raw_input_device(hwnd, 0x01, 0x02, RIDEV_INPUTSINK) {
                let err = format!(
                    "RegisterRawInputDevices failed: {}",
                    std::io::Error::last_os_error()
                );
                DestroyWindow(hwnd);
                return Err(err);
            }
            on_ready();
            let result = msg_loop(handle_direct_message);
            unregister_raw_input_device(0x01, 0x02);
            DestroyWindow(hwnd);
            result
        }
    }

    unsafe fn unregister_raw_input_device(usage_page: u16, usage: u16) {
        let rid = RAWINPUTDEVICE {
            usUsagePage: usage_page,
            usUsage: usage,
            dwFlags: RIDEV_REMOVE,
            hwndTarget: null_mut(),
        };
        let _ = RegisterRawInputDevices(&rid, 1, mem::size_of::<RAWINPUTDEVICE>() as u32);
    }

    fn bench_wh_mouse_ll() -> Result<RunStats, String> {
        run_wh_mouse_ll(|| {})
    }

    fn bench_rawinput_wndproc() -> Result<RunStats, String> {
        run_rawinput_wndproc(|| {})
    }

    fn bench_rawinput_direct() -> Result<RunStats, String> {
        run_rawinput_direct(|| {})
    }

    // ── Result handling ───────────────────────────────────────────────────────

    fn judge_result(name: &str, stats: Result<RunStats, String>, auto: bool) -> BenchResult {
        let outcome = match stats {
            Ok(stats) if auto && stats.events == 0 => {
                Err("auto stimulus delivered 0 events".to_string())
            }
            other => other,
        };
        BenchResult {
            name: name.to_string(),
            outcome,
        }
    }

    fn format_metrics(result: &BenchResult) -> String {
        match &result.outcome {
            Ok(stats) => format!(
                "{:>8.3} ms total  ({:>5.1} µs/s, {} events)",
                stats.cpu.as_secs_f64() * 1000.0,
                us_per_s(stats.cpu, stats.wall),
                stats.events
            ),
            Err(e) => format!("FAILED ({e})"),
        }
    }

    fn json_escape(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        }
        out
    }

    fn json_result(result: &BenchResult) -> String {
        match &result.outcome {
            Ok(stats) => format!(
                "{{\"name\": \"{}\", \"success\": true, \"error\": null, \"cpu_ms\": {:.3}, \"cpu_us_per_s\": {:.1}, \"events\": {}, \"wall_ms\": {:.1}}}",
                json_escape(&result.name),
                stats.cpu.as_secs_f64() * 1000.0,
                us_per_s(stats.cpu, stats.wall),
                stats.events,
                stats.wall.as_secs_f64() * 1000.0
            ),
            Err(e) => format!(
                "{{\"name\": \"{}\", \"success\": false, \"error\": \"{}\", \"cpu_ms\": null, \"cpu_us_per_s\": null, \"events\": 0, \"wall_ms\": null}}",
                json_escape(&result.name),
                json_escape(e)
            ),
        }
    }

    fn print_json(results: &[BenchResult]) {
        println!("{{");
        println!("  \"results\": [");
        for (i, result) in results.iter().enumerate() {
            let comma = if i + 1 < results.len() { "," } else { "" };
            println!("    {}{}", json_result(result), comma);
        }
        println!("  ]");
        println!("}}");
    }

    // ── Worker process protocol ───────────────────────────────────────────────

    fn encode_worker_stats(stats: &RunStats) -> String {
        format!(
            "OK\t{}\t{}\t{}",
            stats.cpu.as_nanos(),
            stats.wall.as_nanos(),
            stats.events
        )
    }

    fn encode_worker_error(error: &str) -> String {
        format!("ERR\t{}", error.replace(['\t', '\r', '\n'], " "))
    }

    fn parse_worker_result(line: &str) -> Result<RunStats, String> {
        let (tag, rest) = line
            .split_once('\t')
            .ok_or_else(|| format!("malformed worker output: {line:?}"))?;
        match tag {
            "OK" => {
                let mut fields = rest.split('\t');
                let cpu_ns = fields
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                    .ok_or_else(|| format!("malformed worker result: {line:?}"))?;
                let wall_ns = fields
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                    .ok_or_else(|| format!("malformed worker result: {line:?}"))?;
                let events = fields
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                    .ok_or_else(|| format!("malformed worker result: {line:?}"))?;
                if fields.next().is_some() {
                    return Err(format!("malformed worker result: {line:?}"));
                }
                Ok(RunStats {
                    cpu: Duration::from_nanos(cpu_ns),
                    wall: Duration::from_nanos(wall_ns),
                    events,
                })
            }
            "ERR" => Err(rest.to_string()),
            _ => Err(format!("unknown worker response: {line:?}")),
        }
    }

    fn announce_ready_and_wait() {
        println!("READY");
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
    }

    fn run_worker(backend: usize) -> i32 {
        let mut ready = || announce_ready_and_wait();
        let result = run_backend(backend, &mut ready);
        match result {
            Ok(stats) => {
                println!("{}", encode_worker_stats(&stats));
                let _ = std::io::stdout().flush();
                0
            }
            Err(e) => {
                println!("{}", encode_worker_error(&e));
                let _ = std::io::stdout().flush();
                1
            }
        }
    }

    fn run_backend(backend: usize, on_ready: &mut dyn FnMut()) -> Result<RunStats, String> {
        match backend {
            1 => run_wh_mouse_ll(&mut *on_ready),
            2 => run_rawinput_wndproc(&mut *on_ready),
            3 => run_rawinput_direct(&mut *on_ready),
            _ => Err(format!("unknown backend id: {backend}")),
        }
    }

    // ── Parallel mode (one process per backend) ───────────────────────────────

    struct Worker {
        child: Child,
        reader: BufReader<ChildStdout>,
        stdin: Option<ChildStdin>,
    }

    fn spawn_worker(exe: &Path, backend: usize) -> Result<Worker, String> {
        let mut child = Command::new(exe)
            .arg("--worker")
            .arg(backend.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("spawn worker: {e}"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "worker stdout unavailable".to_string())?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "worker stdin unavailable".to_string())?;
        Ok(Worker {
            child,
            reader: BufReader::new(stdout),
            stdin: Some(stdin),
        })
    }

    fn read_worker_line(reader: &mut BufReader<ChildStdout>) -> Result<String, String> {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|e| format!("read worker output: {e}"))?;
        if read == 0 {
            return Err("worker exited before sending a result".to_string());
        }
        Ok(line.trim_end().to_string())
    }

    fn wait_ready(reader: &mut BufReader<ChildStdout>) -> Result<(), String> {
        let line = read_worker_line(reader)?;
        if line == "READY" {
            Ok(())
        } else {
            match parse_worker_result(&line) {
                Err(e) => Err(e),
                Ok(_) => Err(format!("expected READY from worker, got {line:?}")),
            }
        }
    }

    fn drive_stimulus(hz: u32) {
        let stim_interval_ns = 1_000_000_000 / hz.max(1) as u64;
        let wall_start = Instant::now();
        let mut stim_count = 0u64;
        loop {
            unsafe {
                send_mouse_event();
            }
            stim_count += 1;
            let expected = Duration::from_nanos(stim_count.saturating_mul(stim_interval_ns));
            let actual = wall_start.elapsed();
            if actual >= Duration::from_secs(BENCH_SECS) {
                break;
            }
            if actual < expected {
                thread::sleep(expected - actual);
            }
        }
    }

    fn run_parallel(hz: u32, json: bool, auto: bool) {
        if auto {
            println!(
                "Mouse listener CPU benchmark (parallel, auto @ {} Hz)",
                hz
            );
        } else {
            println!("Mouse listener CPU benchmark (parallel, manual input)");
        }
        println!(
            "All 3 approaches run in isolated worker processes for {} s\n",
            BENCH_SECS
        );

        let exe = std::env::current_exe();
        let mut outcomes: Vec<Option<Result<RunStats, String>>> =
            (0..BACKEND_NAMES.len()).map(|_| None).collect();
        let mut workers: Vec<Option<Worker>> = Vec::with_capacity(BACKEND_NAMES.len());

        for (i, _) in BACKEND_NAMES.iter().enumerate() {
            let result = match &exe {
                Ok(exe) => spawn_worker(exe, i + 1).and_then(|mut worker| {
                    wait_ready(&mut worker.reader)?;
                    Ok(worker)
                }),
                Err(e) => Err(format!("cannot resolve current executable: {e}")),
            };
            match result {
                Ok(worker) => workers.push(Some(worker)),
                Err(e) => {
                    outcomes[i] = Some(Err(e));
                    workers.push(None);
                }
            }
        }

        let mut any_ready = false;
        for (i, worker) in workers.iter_mut().enumerate() {
            if let Some(worker) = worker {
                match worker.stdin.take() {
                    Some(mut stdin) => {
                        let write_result = stdin.write_all(b"GO\n").and_then(|_| stdin.flush());
                        drop(stdin);
                        if let Err(e) = write_result {
                            outcomes[i] = Some(Err(format!("failed to start worker: {e}")));
                        } else {
                            any_ready = true;
                        }
                    }
                    None => {
                        outcomes[i] = Some(Err("worker stdin unavailable".to_string()));
                    }
                }
            }
        }

        if any_ready {
            if auto {
                drive_stimulus(hz);
            } else {
                thread::sleep(Duration::from_secs(BENCH_SECS));
            }
        }

        for (i, worker) in workers.into_iter().enumerate() {
            let Some(mut worker) = worker else {
                continue;
            };
            if outcomes[i].is_some() {
                let _ = worker.child.kill();
                let _ = worker.child.wait();
                continue;
            }
            let outcome = match read_worker_line(&mut worker.reader) {
                Ok(line) => parse_worker_result(&line),
                Err(e) => Err(e),
            };
            let _ = worker.child.wait();
            outcomes[i] = Some(outcome);
        }

        let results: Vec<BenchResult> = BACKEND_NAMES
            .iter()
            .zip(outcomes)
            .map(|(name, outcome)| {
                let outcome = outcome.unwrap_or_else(|| Err("worker produced no result".into()));
                judge_result(name, outcome, auto)
            })
            .collect();

        for result in &results {
            println!("  {:<40}  {}", result.name, format_metrics(result));
        }
        if json {
            print_json(&results);
        }
    }

    // ── Sequential mode ───────────────────────────────────────────────────────

    fn run_bench(
        name: &str,
        f: fn() -> Result<RunStats, String>,
        auto: bool,
        hz: u32,
    ) -> BenchResult {
        if auto {
            print!("  {:<40}  (auto @ {} Hz)  ", name, hz);
        } else {
            print!("  {:<40}  ", name);
        }
        let _ = std::io::stdout().flush();

        AUTO_ENABLED.store(auto, Ordering::Relaxed);
        STIM_HZ.store(hz, Ordering::Relaxed);
        let stats = f();
        AUTO_ENABLED.store(false, Ordering::Relaxed);

        let result = judge_result(name, stats, auto);
        println!("{}", format_metrics(&result));
        result
    }

    fn parse_hz(raw: &str) -> Result<u32, String> {
        let hz: u32 = raw
            .parse()
            .map_err(|_| format!("invalid HZ value: {raw:?}"))?;
        if hz == 0 {
            return Err(format!("HZ must be >= 1, got {raw:?}"));
        }
        Ok(hz)
    }

    fn parse_worker_id(raw: &str) -> Result<usize, String> {
        match raw.parse::<usize>() {
            Ok(id) if (1..=3).contains(&id) => Ok(id),
            _ => Err(format!("invalid worker id: {raw:?} (expected 1-3)")),
        }
    }

    fn parse_args_from(args: &[String]) -> Result<Args, String> {
        let mut parsed = Args {
            auto: false,
            hz: 100,
            json: false,
            only: None,
            sequential: false,
            worker: None,
            help: false,
        };
        let mut i = 0;
        while i < args.len() {
            let arg = args[i].as_str();
            if arg == "--auto" || arg == "-a" {
                if i + 1 >= args.len() {
                    return Err(format!("{arg} requires a HZ value"));
                }
                i += 1;
                parsed.auto = true;
                parsed.hz = parse_hz(&args[i])?;
            } else if let Some(value) =
                arg.strip_prefix("--auto=").or_else(|| arg.strip_prefix("-a="))
            {
                parsed.auto = true;
                parsed.hz = parse_hz(value)?;
            } else if arg == "--hz" {
                if i + 1 >= args.len() {
                    return Err("--hz requires a value".to_string());
                }
                i += 1;
                parsed.hz = parse_hz(&args[i])?;
            } else if let Some(value) = arg.strip_prefix("--hz=") {
                parsed.hz = parse_hz(value)?;
            } else if arg == "--json" || arg == "-j" {
                parsed.json = true;
            } else if arg == "--sequential" || arg == "-s" {
                parsed.sequential = true;
            } else if arg == "--only" {
                if i + 1 < args.len() {
                    i += 1;
                    parsed.only = args[i].parse::<usize>().ok().filter(|n| (1..=3).contains(n));
                }
            } else if let Some(value) = arg.strip_prefix("--only=") {
                parsed.only = value.parse::<usize>().ok().filter(|n| (1..=3).contains(n));
            } else if arg == "--worker" {
                if i + 1 >= args.len() {
                    return Err("--worker requires a backend id (1-3)".to_string());
                }
                i += 1;
                parsed.worker = Some(parse_worker_id(&args[i])?);
            } else if let Some(value) = arg.strip_prefix("--worker=") {
                parsed.worker = Some(parse_worker_id(value)?);
            } else if arg == "--help" || arg == "-h" {
                parsed.help = true;
            }
            i += 1;
        }
        Ok(parsed)
    }

    fn print_usage() {
        eprintln!(
            "mouse_bench — mouse listener CPU benchmark

USAGE:
    mouse_bench.exe [OPTIONS]

OPTIONS:
    -a, --auto <HZ>       Auto-generate mouse movement at given rate (default 100 Hz)
    -j, --json            Output results as JSON
    -s, --sequential      Run approaches sequentially instead of in parallel
    --hz <HZ>             Stimulus rate in Hz (default 100)
    --only <1|2|3>        Run only one approach by number (sequential mode only)
    -h, --help            Print this help message and exit
"
        );
    }

    pub fn main() {
        let raw: Vec<String> = std::env::args().skip(1).collect();
        let args = match parse_args_from(&raw) {
            Ok(args) => args,
            Err(e) => {
                eprintln!("mouse_bench: {e}");
                eprintln!();
                print_usage();
                std::process::exit(2);
            }
        };
        if args.help {
            print_usage();
            return;
        }
        if let Some(backend) = args.worker {
            std::process::exit(run_worker(backend));
        }

        if !args.sequential {
            run_parallel(args.hz, args.json, args.auto);
            return;
        }

        if args.auto {
            println!(
                "Mouse listener CPU benchmark (sequential, auto @ {} Hz)",
                args.hz
            );
        } else {
            println!("Mouse listener CPU benchmark (sequential, manual)");
        }
        println!("Test duration: {} s per approach\n", BENCH_SECS);

        type BenchFn = fn() -> Result<RunStats, String>;
        let approaches: [(&str, BenchFn); 3] = [
            (BACKEND_NAMES[0], bench_wh_mouse_ll),
            (BACKEND_NAMES[1], bench_rawinput_wndproc),
            (BACKEND_NAMES[2], bench_rawinput_direct),
        ];

        let mut results = Vec::new();
        for (i, (name, f)) in approaches.iter().enumerate() {
            if let Some(only_n) = args.only {
                if i + 1 != only_n {
                    continue;
                }
            }
            println!(
                "[{}/{}] {}  ({} @ {} Hz)",
                i + 1,
                approaches.len(),
                name,
                if args.auto { "auto" } else { "manual" },
                args.hz
            );
            let result = run_bench(name, *f, args.auto, args.hz);
            results.push(result);
            println!();
        }

        if args.json {
            print_json(&results);
        } else {
            println!("{:─^60}", "");
            println!("Lower CPU time = better (less per-mouse-move overhead).");
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn strings(items: &[&str]) -> Vec<String> {
            items.iter().map(|s| s.to_string()).collect()
        }

        #[test]
        fn parse_args_accepts_auto_and_hz_forms() {
            let a = parse_args_from(&strings(&["--auto", "200"])).unwrap();
            assert!(a.auto);
            assert_eq!(a.hz, 200);
            let a = parse_args_from(&strings(&["--auto=200"])).unwrap();
            assert!(a.auto);
            assert_eq!(a.hz, 200);
            let a = parse_args_from(&strings(&["-a", "200"])).unwrap();
            assert!(a.auto);
            assert_eq!(a.hz, 200);
            let a = parse_args_from(&strings(&["-a=250"])).unwrap();
            assert!(a.auto);
            assert_eq!(a.hz, 250);
            let a = parse_args_from(&strings(&["--hz", "150"])).unwrap();
            assert!(!a.auto);
            assert_eq!(a.hz, 150);
            let a = parse_args_from(&strings(&["--hz=200"])).unwrap();
            assert!(!a.auto);
            assert_eq!(a.hz, 200);
            let a = parse_args_from(&strings(&["--sequential", "--json", "--only=2"])).unwrap();
            assert!(a.sequential);
            assert!(a.json);
            assert_eq!(a.only, Some(2));
            assert!(!a.help);
        }

        #[test]
        fn parse_args_rejects_invalid_or_missing_hz() {
            for bad in [
                vec!["--auto"],
                vec!["--auto", "abc"],
                vec!["--auto=0"],
                vec!["--auto="],
                vec!["-a"],
                vec!["-a=xyz"],
                vec!["--hz"],
                vec!["--hz=0"],
                vec!["--hz", "nope"],
                vec!["--auto", "--json"],
            ] {
                assert!(
                    parse_args_from(&strings(&bad)).is_err(),
                    "expected error for {bad:?}"
                );
            }
        }

        #[test]
        fn parse_args_accepts_worker_mode() {
            let a = parse_args_from(&strings(&["--worker", "2"])).unwrap();
            assert_eq!(a.worker, Some(2));
            let a = parse_args_from(&strings(&["--worker=3"])).unwrap();
            assert_eq!(a.worker, Some(3));
            assert!(parse_args_from(&strings(&["--worker"])).is_err());
            assert!(parse_args_from(&strings(&["--worker", "9"])).is_err());
            let a = parse_args_from(&strings(&["--worker=1"])).unwrap();
            assert!(!a.auto);
        }

        #[test]
        fn auto_with_zero_events_is_rejected() {
            let stats = RunStats {
                cpu: Duration::from_millis(1),
                wall: Duration::from_secs(BENCH_SECS),
                events: 0,
            };
            let result = judge_result("x", Ok(stats), true);
            assert!(result.outcome.is_err());
            assert!(format_metrics(&result).contains("FAILED"));
            let json = json_result(&result);
            assert!(json.contains("\"success\": false"), "{json}");
            assert!(!json.contains("\"cpu_ms\": 0.000"), "{json}");
            // Manual mode may legitimately observe zero events.
            let manual = judge_result("x", Ok(stats), false);
            assert!(manual.outcome.is_ok());
        }

        #[test]
        fn successful_zero_cpu_is_not_failed_and_json_reports_success() {
            let stats = RunStats {
                cpu: Duration::ZERO,
                wall: Duration::from_secs(BENCH_SECS),
                events: 5,
            };
            let result = judge_result("x", Ok(stats), true);
            let metrics = format_metrics(&result);
            assert!(!metrics.contains("FAILED"), "{metrics}");
            assert!(metrics.contains("ms total"), "{metrics}");
            assert!(metrics.contains("5 events"), "{metrics}");
            let json = json_result(&result);
            assert!(json.contains("\"success\": true"), "{json}");
            assert!(json.contains("\"error\": null"), "{json}");
            assert!(json.contains("\"events\": 5"), "{json}");
            assert!(json.contains("\"cpu_ms\": 0.000"), "{json}");
        }

        #[test]
        fn failed_result_json_marks_failure_without_zero_rates() {
            let result = judge_result("x", Err("boom".to_string()), false);
            let json = json_result(&result);
            assert!(json.contains("\"success\": false"), "{json}");
            assert!(json.contains("\"error\": \"boom\""), "{json}");
            assert!(json.contains("\"cpu_ms\": null"), "{json}");
            assert!(json.contains("\"cpu_us_per_s\": null"), "{json}");
            assert!(!json.contains("0.0"), "{json}");
            assert!(format_metrics(&result).contains("FAILED"));
        }

        #[test]
        fn early_quit_uses_actual_wall_time_for_rate() {
            let stats = RunStats {
                cpu: Duration::from_millis(2),
                wall: Duration::from_secs(2),
                events: 1,
            };
            let result = judge_result("x", Ok(stats), false);
            let metrics = format_metrics(&result);
            assert!(metrics.contains("1000.0 µs/s"), "{metrics}");
            let json = json_result(&result);
            assert!(json.contains("\"cpu_us_per_s\": 1000.0"), "{json}");
            assert!(json.contains("\"wall_ms\": 2000.0"), "{json}");
        }

        #[test]
        fn worker_result_encoding_roundtrips() {
            let stats = RunStats {
                cpu: Duration::from_millis(12),
                wall: Duration::from_millis(6000),
                events: 42,
            };
            let line = encode_worker_stats(&stats);
            assert_eq!(parse_worker_result(&line).unwrap(), stats);
            let err = encode_worker_error("bad\tinput\nline");
            assert_eq!(err.matches('\t').count(), 1, "{err:?}");
            assert_eq!(parse_worker_result(&err).unwrap_err(), "bad input line");
            assert!(parse_worker_result("garbage").is_err());
        }

        #[test]
        fn every_wm_input_branch_calls_def_window_proc() {
            let src = include_str!("main.rs");
            let prod = src.split("#[cfg(test)]").next().unwrap();
            let mut branches = 0;
            for (idx, _) in prod.match_indices("WM_INPUT") {
                let before = prod[..idx].trim_end();
                if !before.ends_with("==") {
                    continue;
                }
                branches += 1;
                let end = (idx + 600).min(prod.len());
                let tail = &prod[idx..end];
                assert!(
                    tail.contains("DefWindowProcA"),
                    "WM_INPUT branch at byte {idx} skips DefWindowProcA"
                );
            }
            assert_eq!(branches, 2, "expected two WM_INPUT branches");
        }

        #[test]
        fn benchmark_no_longer_posts_synthetic_mouse_messages() {
            let src = include_str!("main.rs");
            let prod = src.split("#[cfg(test)]").next().unwrap();
            assert!(
                !prod.contains("PostMessageA"),
                "synthetic WM_MOUSEMOVE post remains"
            );
            assert!(
                !prod.contains("STIM_HWND"),
                "raw-input-only stimulus state remains"
            );
            assert!(
                !prod.contains("RIDEV_NOLEGACY"),
                "raw input flags must match production RIDEV_INPUTSINK"
            );
            assert!(
                !prod.contains("thread::spawn"),
                "raw input benches must not run in-process threads"
            );
            assert!(
                prod.contains("--worker"),
                "parallel mode should use isolated worker processes"
            );
            assert!(prod.matches("RIDEV_INPUTSINK").count() >= 2);
        }
    }
}

#[cfg(windows)]
fn main() {
    imp::main();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("mouse_bench is only supported on Windows.");
    std::process::exit(1);
}
