use std::cell::Cell;
use std::collections::VecDeque;
use std::io::BufRead;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::State;

use crate::zapret::engine::{self, Engine};
use crate::zapret::strategy;
use crate::{logs, util, AppState};

/// Serializes start, stop, engine switch, tests, autostart and updates.
/// Async work (downloads) must not run while this guard is held.
static LIFECYCLE: Mutex<()> = Mutex::new(());

thread_local! {
    static LIFECYCLE_DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// Held across a start/stop/switch. Re-entrant on the same thread so a stop
/// can call the shared cleanup without deadlocking. Do not hold it across `.await`.
pub struct LifecycleGuard {
    _guard: Option<std::sync::MutexGuard<'static, ()>>,
}

pub fn lock_lifecycle() -> LifecycleGuard {
    LIFECYCLE_DEPTH.with(|depth| {
        if depth.get() > 0 {
            depth.set(depth.get() + 1);
            LifecycleGuard { _guard: None }
        } else {
            let guard = LIFECYCLE.lock().unwrap_or_else(|err| err.into_inner());
            depth.set(1);
            LifecycleGuard {
                _guard: Some(guard),
            }
        }
    })
}

impl Drop for LifecycleGuard {
    fn drop(&mut self) {
        LIFECYCLE_DEPTH.with(|depth| {
            depth.set(depth.get().saturating_sub(1));
        });
    }
}

/// One EasyZapret-owned launch. Status is cleared only when this pid exits.
pub struct ManagedLaunch {
    pub engine: Engine,
    pub strategy: String,
    pub pid: u32,
    pub source: String,
    pub child: Option<Child>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineConflict {
    pub pid: u32,
    pub path: String,
}

#[derive(Debug, Clone)]
pub struct ObservedZapret {
    pub engine: Engine,
    pub running: bool,
    pub pid: Option<u32>,
    pub source: Option<String>,
    pub strategy: Option<String>,
    pub conflicts: Vec<EngineConflict>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ownership {
    Ours,
    Foreign,
    Ignore,
}

const INIT_WAIT: Duration = Duration::from_secs(3);
const STOP_WAIT: Duration = Duration::from_secs(8);

fn name_is_engine_binary(name: &str) -> bool {
    name.eq_ignore_ascii_case("winws.exe") || name.eq_ignore_ascii_case("winws2.exe")
}

/// `Ours` only when the full path is this install's engine exe.
/// A named winws anywhere else is `Foreign` and must not be killed.
pub(crate) fn classify_engine_process(name: &str, exe: Option<&Path>, engine: Engine) -> Ownership {
    if !name_is_engine_binary(name) {
        return Ownership::Ignore;
    }
    match exe {
        Some(path) if strategy::same_exe_path(path, &engine.exe_path()) => Ownership::Ours,
        Some(_) => Ownership::Foreign,
        None => Ownership::Foreign,
    }
}

fn snapshot() -> Option<sysinfo::System> {
    util::process_snapshot()
}

fn pid_alive(pid: u32) -> bool {
    snapshot().is_some_and(|sys| sys.process(sysinfo::Pid::from_u32(pid)).is_some())
}

pub fn our_processes(engine: Engine) -> Vec<EngineConflict> {
    let Some(sys) = snapshot() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for process in sys.processes().values() {
        let name = process.name().to_string_lossy();
        let exe = process.exe();
        if classify_engine_process(&name, exe, engine) == Ownership::Ours {
            found.push(EngineConflict {
                pid: process.pid().as_u32(),
                path: exe
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| engine.exe_path().display().to_string()),
            });
        }
    }
    found.sort_by_key(|item| item.pid);
    found
}

pub fn foreign_conflicts(engine: Engine) -> Vec<EngineConflict> {
    let Some(sys) = snapshot() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for process in sys.processes().values() {
        let name = process.name().to_string_lossy();
        let exe = process.exe();
        if classify_engine_process(&name, exe, engine) != Ownership::Foreign {
            continue;
        }
        // The other engine of this install is stopped explicitly, not reported
        // as someone else's winws.
        if exe.is_some_and(|path| {
            strategy::same_exe_path(path, &Engine::Zapret1.exe_path())
                || strategy::same_exe_path(path, &Engine::Zapret2.exe_path())
        }) {
            continue;
        }
        found.push(EngineConflict {
            pid: process.pid().as_u32(),
            path: exe
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| format!("{name} (path unavailable)")),
        });
    }
    found.sort_by_key(|item| item.pid);
    found
}

pub fn describe_conflicts(items: &[EngineConflict]) -> String {
    items
        .iter()
        .map(|item| format!("pid {} ({})", item.pid, item.path))
        .collect::<Vec<_>>()
        .join(", ")
}

fn terminate_pid(pid: u32) -> Result<(), String> {
    #[cfg(windows)]
    {
        let (ok, out) =
            crate::util::run_capture("taskkill", &["/PID", &pid.to_string(), "/T", "/F"]);
        if !ok && pid_alive(pid) {
            return Err(format!("failed to terminate pid {pid}: {}", out.trim()));
        }
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
    }
    Ok(())
}

fn kill_child(mut child: Child) -> Result<(), String> {
    let pid = child.id();
    if let Err(error) = child.kill() {
        if pid_alive(pid) {
            return Err(format!("failed to kill pid {pid}: {error}"));
        }
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return Ok(()),
            Ok(None) if !pid_alive(pid) => return Ok(()),
            Ok(None) => {
                if Instant::now() >= deadline {
                    terminate_pid(pid)?;
                    if pid_alive(pid) {
                        return Err(format!("pid {pid} is still running after taskkill"));
                    }
                    return Ok(());
                }
            }
            Err(_) if !pid_alive(pid) => return Ok(()),
            Err(error) => return Err(format!("failed to wait for pid {pid}: {error}")),
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn survivors(engine: Engine) -> Vec<EngineConflict> {
    our_processes(engine)
        .into_iter()
        .filter(|item| pid_alive(item.pid))
        .collect()
}

/// Kills processes whose exe is exactly this install's `engine` binary.
pub fn stop_engine_processes(engine: Engine) -> Result<(), String> {
    for process in our_processes(engine) {
        terminate_pid(process.pid)?;
    }
    let deadline = Instant::now() + STOP_WAIT;
    while Instant::now() < deadline {
        let left = survivors(engine);
        if left.is_empty() {
            return Ok(());
        }
        for process in &left {
            let _ = terminate_pid(process.pid);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let left = survivors(engine);
    if left.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} did not stop: {}",
            engine.exe_name(),
            describe_conflicts(&left)
        ))
    }
}

/// Stops the child we started, the managed service, and both of our engine
/// exes. Foreign winws processes are left running.
pub fn stop_our_install_locked(state: &AppState) -> Result<(), String> {
    if let Some(launch) = util::lock_mutex(&state.launch).take() {
        if let Some(child) = launch.child {
            kill_child(child)?;
        } else if pid_alive(launch.pid) {
            terminate_pid(launch.pid)?;
        }
    }
    crate::zapret::service::stop_our_service_if_managed()?;
    stop_engine_processes(Engine::Zapret1)?;
    stop_engine_processes(Engine::Zapret2)?;
    Ok(())
}

pub fn winws_running() -> bool {
    !our_processes(engine::active()).is_empty()
}

pub fn stop_engine_locked(state: &AppState, engine: Engine) -> Result<(), String> {
    let launch = util::lock_mutex(&state.launch).take();
    if let Some(launch) = launch {
        if launch.engine == engine {
            if let Some(child) = launch.child {
                kill_child(child)?;
            } else if pid_alive(launch.pid) {
                terminate_pid(launch.pid)?;
            }
        } else {
            *util::lock_mutex(&state.launch) = Some(launch);
        }
    }
    if crate::zapret::service::service_image_matches(engine).unwrap_or(false) {
        crate::zapret::service::stop_our_service_if_managed()?;
    }
    stop_engine_processes(engine)?;
    let mut slot = util::lock_mutex(&state.launch);
    if slot
        .as_ref()
        .is_some_and(|launch| launch.engine == engine && !pid_alive(launch.pid))
    {
        *slot = None;
    }
    logs::append("zapret", &format!("{} stopped", engine.exe_name()));
    Ok(())
}

pub fn stop_engine(state: &AppState, engine: Engine) -> Result<(), String> {
    let _guard = lock_lifecycle();
    stop_engine_locked(state, engine)
}

pub fn stop(state: &AppState) -> Result<(), String> {
    stop_engine(state, engine::active())
}

fn remember_launch(state: &AppState, launch: ManagedLaunch) {
    *util::lock_mutex(&state.launch) = Some(launch);
}

fn push_output(buffer: &Mutex<VecDeque<String>>, line: &str) {
    logs::append_raw("zapret", line);
    let mut lines = buffer.lock().unwrap_or_else(|err| err.into_inner());
    lines.push_back(line.to_string());
    while lines.len() > 30 {
        lines.pop_front();
    }
}

fn output_tail(buffer: &Mutex<VecDeque<String>>) -> String {
    let lines = buffer.lock().unwrap_or_else(|err| err.into_inner());
    if lines.is_empty() {
        return "no output".into();
    }
    lines.iter().cloned().collect::<Vec<_>>().join(" | ")
}

pub fn reserve_tests(state: &AppState) -> Result<(), String> {
    let _guard = lock_lifecycle();
    if state.files_busy.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("files_busy".into());
    }
    if state
        .tests_running
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return Err("tests_already_running".into());
    }
    Ok(())
}

pub fn reserve_files(state: &AppState) -> Result<(), String> {
    let _guard = lock_lifecycle();
    if state
        .tests_running
        .load(std::sync::atomic::Ordering::SeqCst)
    {
        return Err("zapret_tests_running".into());
    }
    if state
        .files_busy
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        )
        .is_err()
    {
        return Err("files_busy".into());
    }
    Ok(())
}

pub fn reject_user_start(state: &AppState) -> Result<(), String> {
    if state
        .tests_running
        .load(std::sync::atomic::Ordering::SeqCst)
    {
        return Err("zapret_tests_running".into());
    }
    if state.files_busy.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("files_busy".into());
    }
    Ok(())
}

pub fn start_strategy_locked(
    state: &AppState,
    engine: Engine,
    bat_name: &str,
) -> Result<(), String> {
    super::startup::retry(|| start_strategy_once(state, engine, bat_name))
}

fn start_strategy_once(state: &AppState, engine: Engine, bat_name: &str) -> Result<(), String> {
    let exe = engine.exe_path();
    if !exe.exists() {
        return Err(match engine {
            Engine::Zapret1 => "winws.exe not found — install the legacy Zapret first".into(),
            Engine::Zapret2 => "winws2.exe not found — install Zapret first".into(),
        });
    }
    let bat_path = engine.root_dir().join(bat_name);
    if !bat_path.is_file() {
        return Err(format!("strategy file missing: {}", bat_path.display()));
    }
    let foreign = foreign_conflicts(engine);
    if !foreign.is_empty() {
        return Err(format!(
            "another winws is running: {}",
            describe_conflicts(&foreign)
        ));
    }
    if !our_processes(Engine::Zapret1).is_empty() || !our_processes(Engine::Zapret2).is_empty() {
        return Err("already_running".into());
    }
    if crate::zapret::service::query_service_state("zapret").as_deref() == Some("RUNNING") {
        return Err("service_running".into());
    }

    strategy::ensure_user_lists_for(engine)
        .map_err(|e| format!("failed to create user lists: {e}"))?;

    let args = strategy::winws_args_for(engine, bat_name)?;
    logs::append(
        "zapret",
        &format!("Starting strategy: {bat_name} ({})", engine.as_str()),
    );

    let cwd = match engine {
        Engine::Zapret2 => engine.root_dir(),
        Engine::Zapret1 => engine.bin_dir(),
    };
    let mut child = {
        let mut cmd = crate::util::hidden_command(&exe.to_string_lossy());
        cmd.args(&args)
            .current_dir(&cwd)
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
    let pid = child.id();
    logs::append(
        "zapret",
        &format!("{} spawned (pid {pid})", engine.exe_name()),
    );

    let output = Arc::new(Mutex::new(VecDeque::new()));
    if let Some(stdout) = child.stdout.take() {
        let output = Arc::clone(&output);
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                push_output(&output, &line);
            }
        });
    }
    if let Some(stderr) = child.stderr.take() {
        let output = Arc::clone(&output);
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
            {
                push_output(&output, &line);
            }
        });
    }

    let deadline = Instant::now() + INIT_WAIT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                std::thread::sleep(Duration::from_millis(50));
                let tail = output_tail(&output);
                let message = format!(
                    "{} exited during startup of '{bat_name}' ({status}): {tail}",
                    engine.exe_name()
                );
                logs::error("zapret", &message);
                if super::startup::filter_busy(&tail) {
                    return Err(super::startup::BUSY.into());
                }
                return Err(message);
            }
            Ok(None) if Instant::now() >= deadline => break,
            Ok(None) => {}
            Err(error) => {
                return Err(format!(
                    "could not poll {} pid {pid}: {error}",
                    engine.exe_name()
                ));
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    if !pid_alive(pid) {
        let tail = output_tail(&output);
        let message = format!(
            "{} pid {pid} disappeared during startup of '{bat_name}': {tail}",
            engine.exe_name()
        );
        logs::error("zapret", &message);
        if super::startup::filter_busy(&tail) {
            return Err(super::startup::BUSY.into());
        }
        return Err(message);
    }

    remember_launch(
        state,
        ManagedLaunch {
            engine,
            strategy: bat_name.to_string(),
            pid,
            source: "manual".into(),
            child: Some(child),
        },
    );
    logs::append(
        "zapret",
        &format!("{} is running (pid {pid}, {bat_name})", engine.exe_name()),
    );
    Ok(())
}

pub fn start_strategy_for(state: &AppState, engine: Engine, bat_name: &str) -> Result<(), String> {
    let _guard = lock_lifecycle();
    start_strategy_locked(state, engine, bat_name)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn start_strategy(state: &AppState, bat_name: &str) -> Result<(), String> {
    start_strategy_for(state, engine::active(), bat_name)
}

pub fn remember_service_launch(state: &AppState, engine: Engine, strategy: &str, pid: u32) {
    remember_launch(
        state,
        ManagedLaunch {
            engine,
            strategy: strategy.to_string(),
            pid,
            source: "service".into(),
            child: None,
        },
    );
}

/// Drops the stored launch when that exact pid has exited.
pub fn reconcile_launch(state: &AppState) {
    let mut slot = util::lock_mutex(&state.launch);
    let Some(launch) = slot.as_mut() else {
        return;
    };
    let child_exited = launch
        .child
        .as_mut()
        .and_then(|child| child.try_wait().ok())
        .flatten()
        .is_some();
    if child_exited || !pid_alive(launch.pid) {
        *slot = None;
    }
}

pub fn launch_strategy(state: &AppState) -> Option<String> {
    util::lock_mutex(&state.launch)
        .as_ref()
        .map(|launch| launch.strategy.clone())
}

pub fn observe(state: &AppState, service_state: Option<&str>) -> ObservedZapret {
    reconcile_launch(state);
    let engine = engine::active();
    let launch = util::lock_mutex(&state.launch);
    let ours = our_processes(engine);
    let service_running = service_state == Some("RUNNING");
    let service_ours =
        service_running && crate::zapret::service::service_image_matches(engine).unwrap_or(false);
    let running = !ours.is_empty() || service_ours;
    let (pid, source, strategy) = if let Some(launch) = launch.as_ref() {
        if launch.engine == engine && pid_alive(launch.pid) {
            (
                Some(launch.pid),
                Some(launch.source.clone()),
                Some(launch.strategy.clone()),
            )
        } else if service_ours {
            (
                ours.first().map(|item| item.pid),
                Some("service".into()),
                crate::zapret::service::service_strategy().map(|name| format!("{name}.bat")),
            )
        } else {
            (
                ours.first().map(|item| item.pid),
                ours.first().map(|_| "process".to_string()),
                None,
            )
        }
    } else if service_ours {
        (
            ours.first().map(|item| item.pid),
            Some("service".into()),
            crate::zapret::service::service_strategy().map(|name| format!("{name}.bat")),
        )
    } else {
        (
            ours.first().map(|item| item.pid),
            ours.first().map(|_| "process".to_string()),
            None,
        )
    };
    drop(launch);
    ObservedZapret {
        engine,
        running,
        pid,
        source,
        strategy,
        conflicts: foreign_conflicts(engine),
    }
}

#[tauri::command(async)]
pub fn start_zapret(state: State<'_, AppState>, strategy_file: String) -> Result<(), String> {
    let _guard = lock_lifecycle();
    let engine = engine::active();
    reject_user_start(&state)?;
    match super::service::installed_service_matches_engine(engine)? {
        Some(true) => {
            let pid = super::service::start_installed_service_for(engine)?;
            let strategy = super::service::service_strategy()
                .map(|name| {
                    if name.to_lowercase().ends_with(".bat") {
                        name
                    } else {
                        format!("{name}.bat")
                    }
                })
                .unwrap_or(strategy_file);
            remember_service_launch(&state, engine, &strategy, pid);
            Ok(())
        }
        Some(false) => Err("zapret service ImagePath does not point at the active engine".into()),
        None => start_strategy_locked(&state, engine, &strategy_file),
    }
}

#[tauri::command]
pub fn stop_zapret(state: State<'_, AppState>) -> Result<(), String> {
    let engine = engine::active();
    let _guard = lock_lifecycle();
    stop_engine_locked(&state, engine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreign_winws_is_not_ours() {
        let engine = Engine::Zapret2;
        assert_eq!(
            classify_engine_process("winws2.exe", Some(&engine.exe_path()), engine),
            Ownership::Ours
        );
        assert_eq!(
            classify_engine_process(
                "winws.exe",
                Some(Path::new("D:\\Tools\\zapret\\bin\\winws.exe")),
                engine
            ),
            Ownership::Foreign
        );
        assert_eq!(
            classify_engine_process("winws2.exe", None, engine),
            Ownership::Foreign
        );
        assert_eq!(
            classify_engine_process(
                "notepad.exe",
                Some(Path::new("C:\\Windows\\notepad.exe")),
                engine
            ),
            Ownership::Ignore
        );
    }
}
