use std::io::BufRead;
use std::process::Stdio;

use sysinfo::Process;
use tauri::State;

use crate::zapret::engine::{self, Engine};
use crate::zapret::strategy;
use crate::{logs, util, AppState};

fn normalized_exe(path: &std::path::Path) -> String {
    path.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .to_ascii_lowercase()
}

fn is_engine_process(process: &Process, engine: Engine) -> bool {
    if !process
        .name()
        .to_string_lossy()
        .eq_ignore_ascii_case(engine.exe_name())
    {
        return false;
    }
    match process.exe() {
        Some(exe) => {
            let got = normalized_exe(exe);
            let want = normalized_exe(&engine.exe_path());
            if got == want {
                return true;
            }
            // Accept any copy under the active engine bin/ (short paths, etc.).
            got.starts_with(&normalized_exe(&engine.bin_dir()))
        }
        // Path unavailable (permissions) — name match is enough for status.
        None => true,
    }
}

fn is_any_engine_exe(process: &Process) -> bool {
    let name = process.name().to_string_lossy();
    name.eq_ignore_ascii_case("winws.exe") || name.eq_ignore_ascii_case("winws2.exe")
}

/// True when the active engine's managed binary is running.
pub fn winws_running() -> bool {
    let engine = engine::active();
    util::process_snapshot()
        .map(|sys| {
            sys.processes()
                .values()
                .any(|p| is_engine_process(p, engine))
        })
        .unwrap_or(false)
}

pub fn kill_all_winws() {
    let engine = engine::active();
    let Some(sys) = util::process_snapshot() else {
        return;
    };
    for p in sys.processes().values() {
        if is_engine_process(p, engine) {
            p.kill();
        }
    }
}

/// Force-terminates every winws.exe / winws2.exe (both trees). Needed when
/// switching engines so WinDivert is never held by the inactive binary.
pub fn force_kill_engine_exes() {
    #[cfg(windows)]
    {
        for _ in 0..4 {
            if let Some(sys) = util::process_snapshot() {
                for process in sys.processes().values().filter(|p| is_any_engine_exe(p)) {
                    let pid = process.pid().as_u32().to_string();
                    let _ = crate::util::run_capture("taskkill", &["/PID", &pid, "/T", "/F"]);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
            if !any_engine_exe_running() {
                return;
            }
        }
    }
    if let Some(sys) = util::process_snapshot() {
        for p in sys.processes().values() {
            if is_any_engine_exe(p) {
                p.kill();
            }
        }
    }
}

pub fn any_engine_exe_running() -> bool {
    util::process_snapshot()
        .map(|sys| sys.processes().values().any(is_any_engine_exe))
        .unwrap_or(false)
}

pub fn wait_for_engine_exes_exit(max_wait: std::time::Duration) {
    let deadline = std::time::Instant::now() + max_wait;
    while std::time::Instant::now() < deadline {
        if !any_engine_exe_running() {
            return;
        }
        force_kill_engine_exes();
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
}

/// Force-terminates the active engine binary. On Windows `taskkill /F` is
/// more reliable than sysinfo::Process::kill for processes holding WinDivert
/// and cygwin DLLs in zapret/bin.
pub fn force_kill_winws() {
    #[cfg(windows)]
    let engine = engine::active();
    #[cfg(windows)]
    {
        for _ in 0..4 {
            if let Some(sys) = util::process_snapshot() {
                for process in sys
                    .processes()
                    .values()
                    .filter(|p| is_engine_process(p, engine))
                {
                    let pid = process.pid().as_u32().to_string();
                    let _ = crate::util::run_capture("taskkill", &["/PID", &pid, "/T", "/F"]);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
            if !winws_running() {
                return;
            }
        }
    }
    kill_all_winws();
}

/// Blocks until the active engine exe is gone or `max_wait` elapses.
pub fn wait_for_winws_exit(max_wait: std::time::Duration) {
    let deadline = std::time::Instant::now() + max_wait;
    while std::time::Instant::now() < deadline {
        if !winws_running() {
            return;
        }
        force_kill_winws();
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
}

/// Starts the active engine with arguments from the selected strategy bat.
pub fn start_strategy(state: &AppState, bat_name: &str) -> Result<(), String> {
    let engine = engine::active();
    let exe = engine.exe_path();
    if !exe.exists() {
        return Err(match engine {
            Engine::Zapret1 => "winws.exe not found — install zapret first".into(),
            Engine::Zapret2 => "winws2.exe not found — enable Zapret 2 beta first".into(),
        });
    }
    let bat_path = engine.root_dir().join(bat_name);
    if !bat_path.is_file() {
        return Err(format!("strategy file missing: {}", bat_path.display()));
    }
    if winws_running() {
        return Err("already_running".into());
    }
    // Refuse while the Windows service owns WinDivert.
    let svc = super::service::query_service_state("zapret");
    if svc.as_deref() == Some("RUNNING") {
        return Err("service_running".into());
    }

    strategy::ensure_user_lists_for(engine)
        .map_err(|e| format!("failed to create user lists: {e}"))?;

    logs::append(
        "zapret",
        &format!("Starting strategy: {bat_name} ({})", engine.as_str()),
    );

    // Flowseal launches strategies via `cmd /c bat` from the engine root so
    // GameFilter / %LUA% / `start "…"` match service.bat. Direct winws2 spawns
    // often exited immediately after an engine switch.
    #[cfg(windows)]
    let mut child = {
        let mut cmd = crate::util::hidden_command("cmd.exe");
        cmd.args(["/c", &bat_path.to_string_lossy()])
            .current_dir(engine.root_dir())
            .env("NO_UPDATE_CHECK", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd.spawn().map_err(|e| {
            logs::error(
                "zapret",
                &format!("failed to start {}: {e}", engine.exe_name()),
            );
            format!("failed to start {}: {e}", engine.exe_name())
        })?
    };
    #[cfg(not(windows))]
    let mut child = {
        let args = strategy::winws_args_for(engine, bat_name)?;
        logs::append(
            "zapret",
            &format!("{} args: {}", engine.exe_name(), args.join(" ")),
        );
        let mut cmd = crate::util::hidden_command(&exe.to_string_lossy());
        cmd.args(&args)
            .current_dir(engine.bin_dir())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd.spawn().map_err(|e| {
            logs::error(
                "zapret",
                &format!("failed to start {}: {e}", engine.exe_name()),
            );
            format!("failed to start {}: {e}", engine.exe_name())
        })?
    };

    logs::append(
        "zapret",
        &format!("{} launch pid {}", engine.exe_name(), child.id()),
    );

    if let Some(stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                logs::append_raw("zapret", &line);
            }
        });
    }
    if let Some(stderr) = child.stderr.take() {
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
            {
                logs::append_raw("zapret", &line);
            }
        });
    }

    // Wait for the real engine process (bat uses `start`, so cmd may exit).
    let ready_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < ready_deadline {
        if winws_running() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    if !winws_running() {
        let _ = child.kill();
        let _ = child.wait();
        force_kill_engine_exes();
        let msg = format!(
            "{} did not stay running after '{}'",
            engine.exe_name(),
            bat_name
        );
        logs::error("zapret", &msg);
        return Err(msg);
    }

    *crate::util::lock_mutex(&state.zapret_child) = Some(child);
    *crate::util::lock_mutex(&state.current_strategy) = Some(bat_name.to_string());

    let watch = bat_name.to_string();
    let exe_name = engine.exe_name();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(4));
        if !winws_running() {
            logs::error(
                "zapret",
                &format!(
                    "{exe_name} is not running 4s after start of '{watch}' — it exited early (check the output above)"
                ),
            );
        }
    });
    Ok(())
}

pub fn stop(state: &AppState) {
    if let Some(mut child) = crate::util::lock_mutex(&state.zapret_child).take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    kill_all_winws();
    *crate::util::lock_mutex(&state.current_strategy) = None;
    logs::append(
        "zapret",
        &format!("{} stopped", engine::active().exe_name()),
    );
}

#[tauri::command]
pub fn start_zapret(state: State<'_, AppState>, strategy_file: String) -> Result<(), String> {
    if super::service::query_service_state("zapret").is_some() {
        return super::service::start_installed_service();
    }
    start_strategy(&state, &strategy_file)
}

#[tauri::command]
pub fn stop_zapret(state: State<'_, AppState>) -> Result<(), String> {
    if super::service::query_service_state("zapret").is_some() {
        super::service::stop_installed_service(&state)
    } else {
        stop(&state);
        Ok(())
    }
}
