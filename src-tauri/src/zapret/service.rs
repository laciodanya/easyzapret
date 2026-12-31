use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
#[cfg(any(windows, test))]
use std::path::Path;
#[cfg(windows)]
use std::time::{Duration, Instant};
use tauri::State;

#[cfg(windows)]
use crate::util::run_capture;
use crate::zapret::engine::{self, Engine};
use crate::zapret::strategy;
use crate::{logs, paths, AppState};

const IPSET_DUMMY: &str = "203.0.113.113/32";
#[cfg(windows)]
const HOSTS_BLOCK_START: &str = "# BEGIN EASYZAPRET FLOWSEAL HOSTS";
#[cfg(windows)]
const HOSTS_BLOCK_END: &str = "# END EASYZAPRET FLOWSEAL HOSTS";

fn flowseal_file_url(name: &str) -> String {
    format!(
        "https://raw.githubusercontent.com/{}/refs/heads/main/.service/{name}",
        crate::updates::ZAPRET_REPO
    )
}

async fn download_flowseal_file(name: &str) -> Result<String, String> {
    let client = reqwest::Client::builder()
        .user_agent("EasyZapret/0.6")
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(flowseal_file_url(name))
        .send()
        .await
        .map_err(|e| format!("network error: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let bytes = response.bytes().await.map_err(|e| e.to_string())?;
    if bytes.is_empty() || bytes.len() > 4 * 1024 * 1024 {
        return Err(format!("unexpected {name} size: {} bytes", bytes.len()));
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| format!("{name} is not UTF-8"))
}

fn normalized_hash(text: &str) -> String {
    let normalized = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    format!("{:x}", Sha256::digest(normalized.as_bytes()))
}

fn host_records(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let fields = line
                .split('#')
                .next()?
                .split_whitespace()
                .collect::<Vec<_>>();
            if fields.len() < 2 {
                return None;
            }
            Some(
                fields[1..]
                    .iter()
                    .map(|host| (fields[0].to_ascii_lowercase(), host.to_ascii_lowercase()))
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .collect()
}

fn hosts_are_current(installed: &str, reference: &str) -> bool {
    let current: HashSet<_> = host_records(installed).into_iter().collect();
    !host_records(reference).is_empty()
        && host_records(reference)
            .iter()
            .all(|record| current.contains(record))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataUpdateStatus {
    pub component: String,
    pub update_available: bool,
    pub latest_hash: Option<String>,
    pub error: Option<String>,
}

#[tauri::command]
pub async fn check_data_updates() -> Vec<DataUpdateStatus> {
    let mut result = Vec::with_capacity(2);
    match download_flowseal_file("ipset-service.txt").await {
        Ok(remote) => {
            let list = super::engine::active().lists_dir();
            let current = if ipset_mode() == "loaded" {
                std::fs::read_to_string(list.join("ipset-all.txt")).ok()
            } else {
                std::fs::read_to_string(list.join("ipset-all.txt.backup")).ok()
            };
            let latest_hash = normalized_hash(&remote);
            result.push(DataUpdateStatus {
                component: "ipset".into(),
                update_available: current.as_deref().map(normalized_hash).as_deref()
                    != Some(latest_hash.as_str()),
                latest_hash: Some(latest_hash),
                error: None,
            });
        }
        Err(error) => result.push(DataUpdateStatus {
            component: "ipset".into(),
            update_available: false,
            latest_hash: None,
            error: Some(error),
        }),
    }
    match download_flowseal_file("hosts").await {
        Ok(remote) => {
            #[cfg(windows)]
            let hosts_path = crate::util::windows_directory()
                .ok()
                .map(|p| p.join("System32/drivers/etc/hosts"));
            #[cfg(not(windows))]
            let hosts_path = Some(std::path::PathBuf::from("/etc/hosts"));
            let current = hosts_path
                .as_deref()
                .and_then(|path| std::fs::read_to_string(path).ok())
                .unwrap_or_default();
            result.push(DataUpdateStatus {
                component: "hosts".into(),
                update_available: !hosts_are_current(&current, &remote),
                latest_hash: Some(normalized_hash(&remote)),
                error: None,
            });
        }
        Err(error) => result.push(DataUpdateStatus {
            component: "hosts".into(),
            update_available: false,
            latest_hash: None,
            error: Some(error),
        }),
    }
    result
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZapretStatus {
    /// Our install's engine exe is running, or its service is RUNNING.
    pub running: bool,
    /// Strategy of the launch we confirmed, or the service strategy.
    pub current_strategy: Option<String>,
    pub engine: String,
    pub launch_source: Option<String>,
    pub launch_pid: Option<u32>,
    /// winws/winws2 processes that are not this install's active engine.
    pub conflicts: Vec<super::process::EngineConflict>,
    pub service_installed: bool,
    pub service_state: Option<String>,
    /// Strategy name stored in the registry by Install Service
    pub service_strategy: Option<String>,
    pub windivert_state: Option<String>,
    pub windivert_sys_present: bool,
}

/// Parses `sc query <name>` output and returns the STATE value (e.g. RUNNING).
pub fn query_service_state(name: &str) -> Option<String> {
    #[cfg(not(windows))]
    {
        let _ = name;
        None
    }
    #[cfg(windows)]
    {
        let (ok, out) = run_capture("sc", &["query", name]);
        if !ok && !out.to_uppercase().contains("STATE") {
            return None;
        }
        for line in out.lines() {
            let upper = line.to_uppercase();
            if upper.contains("STATE") {
                // "        STATE              : 4  RUNNING"
                let tail = line.split(':').nth(1)?.trim();
                let word = tail.split_whitespace().last()?.to_string();
                return Some(word);
            }
        }
        None
    }
}

fn registry_strategy() -> Option<String> {
    #[cfg(not(windows))]
    {
        None
    }
    #[cfg(windows)]
    {
        let (ok, out) = run_capture(
            "reg",
            &[
                "query",
                r"HKLM\System\CurrentControlSet\Services\zapret",
                "/v",
                "zapret-discord-youtube",
            ],
        );
        if !ok {
            return None;
        }
        for line in out.lines() {
            if line.contains("zapret-discord-youtube") {
                // "    zapret-discord-youtube    REG_SZ    general (ALT5)"
                if let Some(pos) = line.find("REG_SZ") {
                    let value = line[pos + "REG_SZ".len()..].trim();
                    if !value.is_empty() {
                        return Some(value.to_string());
                    }
                }
            }
        }
        None
    }
}

pub fn service_strategy() -> Option<String> {
    registry_strategy()
}

/// `Some(true)` when the registered zapret service is running, `Some(false)`
/// when it is installed and stopped, `None` when it is absent.
/// Refuses a service whose executable lives outside the EasyZapret data dir.
pub fn prepare_managed_service_switch() -> Result<Option<bool>, String> {
    #[cfg(not(windows))]
    {
        Ok(None)
    }
    #[cfg(windows)]
    {
        let Some(state) = query_service_state("zapret") else {
            return Ok(None);
        };
        let image = read_service_image_path()?;
        let exe = strategy::parse_command_line(&image)
            .into_iter()
            .next()
            .ok_or_else(|| format!("zapret ImagePath has no executable: {image}"))?;
        if !path_is_under(&exe, &paths::data_dir()) {
            return Err(format!(
                "zapret service is not managed by EasyZapret (ImagePath {exe}). Remove it before switching engines."
            ));
        }
        Ok(Some(state == "RUNNING" || state == "START_PENDING"))
    }
}

/// `Some(true)` / `Some(false)` when a zapret service is installed and its
/// ImagePath does / doesn't point at the active engine. `None` when no
/// service is registered.
pub fn installed_service_matches_engine(engine: Engine) -> Result<Option<bool>, String> {
    #[cfg(not(windows))]
    {
        let _ = engine;
        Ok(None)
    }
    #[cfg(windows)]
    {
        if query_service_state("zapret").is_none() {
            return Ok(None);
        }
        let image = read_service_image_path()?;
        Ok(Some(strategy::image_path_targets_exe(
            &image,
            &engine.exe_path(),
        )))
    }
}

pub fn service_image_matches(engine: Engine) -> Result<bool, String> {
    Ok(installed_service_matches_engine(engine)?.unwrap_or(false))
}

/// Stops the zapret service when its ImagePath is inside the EasyZapret data
/// directory. A service that does not stop reports its state and PID.
pub fn stop_our_service_if_managed() -> Result<(), String> {
    #[cfg(not(windows))]
    {
        Ok(())
    }
    #[cfg(windows)]
    {
        if query_service_state("zapret").is_none() {
            return Ok(());
        }
        let image = read_service_image_path()?;
        let exe = strategy::parse_command_line(&image)
            .into_iter()
            .next()
            .unwrap_or_default();
        if !path_is_under(&exe, &paths::data_dir()) {
            return Ok(());
        }
        stop_zapret_service_and_wait().map_err(|error| {
            let (_ok, out) = run_capture("sc", &["queryex", "zapret"]);
            let (state, pid) = parse_sc_queryex(&out);
            match (state, pid) {
                (Some(state), Some(pid)) if pid != 0 => {
                    format!("{error} (service {state}, pid {pid})")
                }
                (Some(state), _) => format!("{error} (service {state})"),
                _ => error,
            }
        })
    }
}

#[cfg(any(windows, test))]
pub(crate) fn path_is_under(path: &str, root: &Path) -> bool {
    let path = normalize_service_path(path);
    let root = normalize_service_path(&root.to_string_lossy());
    path == root || path.starts_with(&format!("{root}\\"))
}

#[cfg(any(windows, test))]
fn normalize_service_path(path: &str) -> String {
    path.trim()
        .trim_matches('"')
        .trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

#[cfg(any(windows, test))]
pub(crate) fn parse_reg_sz_value(output: &str) -> Option<String> {
    for line in output.lines() {
        let tag = if line.contains("REG_EXPAND_SZ") {
            "REG_EXPAND_SZ"
        } else if line.contains("REG_SZ") {
            "REG_SZ"
        } else {
            continue;
        };
        let pos = line.find(tag)?;
        let value = line[pos + tag.len()..].trim();
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

#[cfg(any(windows, test))]
pub(crate) fn parse_sc_queryex(text: &str) -> (Option<String>, Option<u32>) {
    let mut state = None;
    let mut pid = None;
    for line in text.lines() {
        let upper = line.to_uppercase();
        if state.is_none() && upper.contains("STATE") {
            state = line
                .split(':')
                .nth(1)
                .and_then(|tail| tail.split_whitespace().last())
                .map(str::to_string);
        }
        if pid.is_none() && upper.contains("PID") && !upper.contains("SPID") {
            pid = line
                .split(':')
                .nth(1)
                .and_then(|tail| tail.trim().parse().ok());
        }
    }
    (state, pid)
}

#[cfg(any(windows, test))]
pub(crate) fn marked_for_deletion(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("marked for deletion") || lower.contains("1072") || lower.contains("помечен")
}

#[cfg(windows)]
fn read_service_image_path() -> Result<String, String> {
    let (ok, out) = run_capture(
        "reg",
        &[
            "query",
            r"HKLM\System\CurrentControlSet\Services\zapret",
            "/v",
            "ImagePath",
        ],
    );
    if !ok {
        return Err(format!("failed to read zapret ImagePath: {}", out.trim()));
    }
    parse_reg_sz_value(&out).ok_or_else(|| format!("zapret ImagePath is missing: {}", out.trim()))
}

#[cfg(windows)]
fn stop_zapret_service_and_wait() -> Result<(), String> {
    if query_service_state("zapret").is_none() {
        return Ok(());
    }
    if query_service_state("zapret").as_deref() != Some("STOPPED") {
        let _ = run_capture("net", &["stop", "zapret"]);
        let _ = run_capture("sc", &["stop", "zapret"]);
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        match query_service_state("zapret").as_deref() {
            None | Some("STOPPED") => return Ok(()),
            _ => std::thread::sleep(Duration::from_millis(300)),
        }
    }
    Err("zapret service did not stop".into())
}

#[cfg(windows)]
fn wait_for_running_pid() -> Result<u32, String> {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut last = String::new();
    while Instant::now() < deadline {
        let (_ok, out) = run_capture("sc", &["queryex", "zapret"]);
        last = out;
        let (state, pid) = parse_sc_queryex(&last);
        if state.as_deref() == Some("STOPPED") && super::startup::filter_busy(&last) {
            logs::error("zapret", &last);
            return Err(super::startup::BUSY.into());
        }
        if state.as_deref() == Some("RUNNING") {
            if let Some(pid) = pid.filter(|pid| *pid != 0) {
                return Ok(pid);
            }
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Err(format!(
        "zapret service did not reach RUNNING: {}",
        last.trim()
    ))
}

#[cfg(windows)]
fn confirm_service_pid(engine: Engine, pid: u32) -> Result<(), String> {
    let Some(sys) = crate::util::process_snapshot() else {
        return Err(format!("zapret service pid {pid} could not be inspected"));
    };
    let Some(process) = sys.process(sysinfo::Pid::from_u32(pid)) else {
        return Err(format!("zapret service pid {pid} is not running"));
    };
    let name = process.name().to_string_lossy();
    if !name.eq_ignore_ascii_case(engine.exe_name()) {
        return Err(format!(
            "zapret service pid {pid} is {name}, expected {}",
            engine.exe_name()
        ));
    }
    match process.exe() {
        Some(path) if strategy::same_exe_path(path, &engine.exe_path()) => Ok(()),
        Some(path) => Err(format!(
            "zapret service pid {pid} is {}, expected {}",
            path.display(),
            engine.exe_path().display()
        )),
        None => Err(format!(
            "zapret service pid {pid} has no readable executable path"
        )),
    }
}

#[cfg(windows)]
fn write_service_strategy_name(strategy_file: &str) -> Result<(), String> {
    let strategy_name = strategy_file.trim_end_matches(".bat");
    let (ok, out) = run_capture(
        "reg",
        &[
            "add",
            r"HKLM\System\CurrentControlSet\Services\zapret",
            "/v",
            "zapret-discord-youtube",
            "/t",
            "REG_SZ",
            "/d",
            strategy_name,
            "/f",
        ],
    );
    if !ok {
        return Err(format!(
            "failed to store the service strategy name: {}",
            out.trim()
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn create_service(bin_path: &str) -> Result<(), String> {
    let mut last = String::new();
    for _ in 0..20 {
        let (ok, out) = run_capture(
            "sc",
            &[
                "create",
                "zapret",
                "binPath=",
                bin_path,
                "DisplayName=",
                "zapret",
                "start=",
                "auto",
            ],
        );
        if ok {
            let _ = run_capture(
                "sc",
                &["description", "zapret", "Zapret DPI bypass software"],
            );
            return Ok(());
        }
        last = out;
        if !marked_for_deletion(&last) {
            return Err(format!("sc create failed: {}", last.trim()));
        }
        // delete → create can land while SCM still has the service marked
        // for deletion. Wait, then configure it if the entry is visible again.
        std::thread::sleep(Duration::from_millis(500));
        if query_service_state("zapret").is_some() {
            return config_service(bin_path);
        }
    }
    Err(format!(
        "zapret service is marked for deletion and could not be recreated: {}",
        last.trim()
    ))
}

#[cfg(windows)]
fn config_service(bin_path: &str) -> Result<(), String> {
    let (ok, out) = run_capture(
        "sc",
        &["config", "zapret", "binPath=", bin_path, "start=", "auto"],
    );
    if !ok {
        return Err(format!("sc config failed: {}", out.trim()));
    }
    let _ = run_capture(
        "sc",
        &["description", "zapret", "Zapret DPI bypass software"],
    );
    Ok(())
}

/// Writes the strategy into the zapret service. An existing service is
/// updated with `sc config` while it is stopped. A missing one is created.
/// `start` controls whether it is started afterwards — an installed-but-stopped
/// service stays stopped when this is false.
pub fn configure_zapret_service_for(
    engine: Engine,
    strategy_file: &str,
    start: bool,
) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = (engine, strategy_file, start);
        Err("Windows only".into())
    }
    #[cfg(windows)]
    {
        strategy::ensure_user_lists_for(engine)
            .map_err(|e| format!("failed to create user lists: {e}"))?;
        let args = strategy::service_launch_args(engine, strategy_file)?;
        let exe = engine.exe_path();
        if !exe.is_file() {
            return Err(format!(
                "{} not found — install {} first",
                engine.exe_name(),
                engine.as_str()
            ));
        }
        tcp_enable();
        let bin_path = strategy::service_image_path(&exe, &args);
        stop_zapret_service_and_wait()?;
        if query_service_state("zapret").is_some() {
            config_service(&bin_path)?;
        } else {
            create_service(&bin_path)?;
        }
        write_service_strategy_name(strategy_file)?;
        logs::append(
            "zapret",
            &format!(
                "Service configured for {} ({})",
                strategy_file.trim_end_matches(".bat"),
                engine.exe_name()
            ),
        );
        if start {
            start_installed_service_for(engine)?;
        }
        Ok(())
    }
}

#[cfg(windows)]
fn rollback_service_start() {
    if let Err(error) = stop_zapret_service_and_wait() {
        logs::error(
            "zapret",
            &format!("rollback of service start failed: {error}"),
        );
        return;
    }
    logs::append("zapret", "rolled back zapret service start via SCM");
}

/// Starts an already installed zapret service without recreating it or
/// changing the strategy stored in its service command line.
/// The ImagePath must already point at `engine`'s executable. After `sc start`
/// this waits until the service is RUNNING and checks that its PID is that exe.
pub fn start_installed_service_for(engine: Engine) -> Result<u32, String> {
    super::startup::retry(|| start_service_once(engine))
}

fn start_service_once(engine: Engine) -> Result<u32, String> {
    #[cfg(not(windows))]
    {
        let _ = engine;
        Err("Windows only".into())
    }
    #[cfg(windows)]
    {
        let Some(_) = query_service_state("zapret") else {
            return Err("zapret service is not installed".into());
        };
        let image = read_service_image_path()?;
        if !strategy::image_path_targets_exe(&image, &engine.exe_path()) {
            let shown = strategy::parse_command_line(&image)
                .into_iter()
                .next()
                .unwrap_or(image);
            return Err(format!(
                "zapret service ImagePath points at {shown}, expected {}",
                engine.exe_path().display()
            ));
        }
        let state_before = query_service_state("zapret");
        let already_active = matches!(
            state_before.as_deref(),
            Some("RUNNING") | Some("START_PENDING")
        );
        // SCM stop is only allowed after *this* sc start returns success.
        // A service that was already running or already starting is left as-is.
        let mut start_succeeded = false;
        if !already_active {
            tcp_enable();
            let (ok, out) = run_capture("sc", &["start", "zapret"]);
            if ok {
                start_succeeded = true;
            } else {
                let now = query_service_state("zapret");
                let pending = out.to_lowercase().contains("start_pending")
                    || out.to_lowercase().contains("1056")
                    || matches!(now.as_deref(), Some("RUNNING") | Some("START_PENDING"));
                if !pending {
                    if super::startup::filter_busy(&out) {
                        logs::error("zapret", &out);
                        return Err(super::startup::BUSY.into());
                    }
                    return Err(format!("failed to start zapret service: {}", out.trim()));
                }
            }
        }
        let pid = match wait_for_running_pid() {
            Ok(pid) => pid,
            Err(error) => {
                // A failed WFP start is already STOPPED. Do not stop a new
                // instance if another controller restarts it in the meantime.
                if start_succeeded && error != super::startup::BUSY {
                    rollback_service_start();
                }
                return Err(error);
            }
        };
        if let Err(error) = confirm_service_pid(engine, pid) {
            if start_succeeded {
                rollback_service_start();
            }
            return Err(error);
        }
        logs::append(
            "zapret",
            &format!(
                "Installed zapret service is RUNNING (pid {pid}, {})",
                engine.exe_name()
            ),
        );
        Ok(pid)
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn start_installed_service() -> Result<(), String> {
    start_installed_service_for(engine::active()).map(|_| ())
}

pub fn zapret_status_from(state: &AppState, service_state: Option<String>) -> ZapretStatus {
    let observed = super::process::observe(state, service_state.as_deref());
    ZapretStatus {
        running: observed.running,
        current_strategy: observed.strategy,
        engine: observed.engine.as_str().to_string(),
        launch_source: observed.source,
        launch_pid: observed.pid,
        conflicts: observed.conflicts,
        service_installed: service_state.is_some(),
        service_state,
        service_strategy: registry_strategy(),
        windivert_state: query_service_state("WinDivert"),
        windivert_sys_present: observed.engine.bin_dir().join("WinDivert64.sys").exists(),
    }
}

#[tauri::command]
pub fn zapret_status(state: State<'_, AppState>) -> ZapretStatus {
    let service_state = query_service_state("zapret");
    zapret_status_from(&state, service_state)
}

/// Enables TCP timestamps like service.bat does before installing/starting.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn tcp_enable() {
    #[cfg(windows)]
    {
        let (_, out) = run_capture("netsh", &["interface", "tcp", "show", "global"]);
        let enabled = out.lines().any(|l| {
            l.to_lowercase().contains("timestamps") && l.to_lowercase().contains("enabled")
        });
        if !enabled {
            let _ = run_capture(
                "netsh",
                &["interface", "tcp", "set", "global", "timestamps=enabled"],
            );
        }
    }
}

/// Install Service: parse strategy args, create or update the stopped zapret
/// service in place, then start it and confirm the PID.
#[tauri::command]
pub fn install_zapret_service(
    state: State<'_, AppState>,
    strategy_file: String,
) -> Result<(), String> {
    let _guard = super::process::lock_lifecycle();
    super::process::reject_user_start(&state)?;
    configure_zapret_service_for(engine::active(), &strategy_file, true)
}

/// Kills winws and stops WinDivert. When `delete_services` is true, also
/// removes the zapret / WinDivert SCM entries so nothing can respawn winws
/// while zapret/bin files are being replaced (mirrors installer hooks.nsh).
pub fn ensure_zapret_released(state: &AppState, delete_services: bool) -> Result<(), String> {
    release_engines(state, delete_services, delete_services)
}

/// Engine switch teardown: stop the zapret service but keep its SCM entry so
/// the next step can `sc config` it in place. Deleting it races with "marked
/// for deletion". WinDivert is only stopped — deleting WinDivert14 left the
/// next start unable to open the driver.
pub fn release_for_engine_switch(state: &AppState) -> Result<(), String> {
    release_engines(state, false, false)
}

fn release_engines(
    state: &AppState,
    delete_zapret_service: bool,
    delete_windivert: bool,
) -> Result<(), String> {
    super::process::stop_our_install_locked(state)?;
    #[cfg(windows)]
    {
        if delete_zapret_service {
            let _ = run_capture("sc", &["delete", "zapret"]);
        }
        for name in ["WinDivert", "WinDivert14"] {
            let _ = run_capture("net", &["stop", name]);
            let _ = run_capture("sc", &["stop", name]);
            if delete_windivert {
                let _ = run_capture("sc", &["delete", name]);
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (delete_zapret_service, delete_windivert);
    }
    Ok(())
}

/// Snapshot of how zapret was running before an update, so the previous
/// state can be restored once the new files are in place.
pub struct ZapretRunState {
    pub engine: super::engine::Engine,
    pub manual_strategy: Option<String>,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub service_installed: bool,
    /// Only consulted on Windows.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub service_was_running: bool,
}

/// Fully stops zapret so its files can be replaced during an update.
pub fn stop_for_update(state: &AppState) -> Result<ZapretRunState, String> {
    let engine = super::engine::active();
    let _guard = super::process::lock_lifecycle();
    #[cfg(windows)]
    let service_installed = query_service_state("zapret").is_some();
    #[cfg(not(windows))]
    let service_installed = false;

    #[cfg(windows)]
    let service_was_running = query_service_state("zapret").as_deref() == Some("RUNNING");
    #[cfg(not(windows))]
    let service_was_running = false;

    let manual_was_running =
        !service_installed && !super::process::our_processes(engine).is_empty();
    let manual_strategy = if manual_was_running {
        super::process::launch_strategy(state)
            .or_else(|| super::engine::selected_strategy(engine))
            .or_else(|| Some("general.bat".into()))
    } else {
        None
    };

    ensure_zapret_released(state, false)?;
    logs::append(
        "zapret",
        "Stopped zapret for update (service registration preserved)",
    );
    Ok(ZapretRunState {
        engine,
        manual_strategy,
        service_installed,
        service_was_running,
    })
}

/// Restores the zapret run state captured by `stop_for_update` after the
/// files have been replaced. The updater keeps its rollback tree until this
/// succeeds.
pub fn restore_after_update(state: &AppState, prev: &ZapretRunState) -> Result<(), String> {
    #[cfg(windows)]
    {
        if prev.service_installed {
            if prev.service_was_running {
                start_installed_service()
                    .map_err(|e| format!("service restart after update failed: {e}"))?;
                wait_for_stable_winws()?;
                if query_service_state("zapret").as_deref() != Some("RUNNING") {
                    return Err("zapret service stopped again after the update".into());
                }
                logs::append("zapret", "Service restarted after update");
            }
            return Ok(());
        }
    }
    if let Some(wanted) = &prev.manual_strategy {
        // The new release may no longer ship the strategy that was running.
        let bat = &if prev.engine.root_dir().join(wanted).is_file() {
            wanted.clone()
        } else {
            super::engine::startable_strategy(prev.engine).unwrap_or_else(|| wanted.clone())
        };
        super::process::start_strategy_for(state, prev.engine, bat)
            .map_err(|e| format!("strategy restart after update failed: {e}"))?;
        wait_for_stable_winws()
            .map_err(|e| format!("strategy '{bat}' did not stay running: {e}"))?;
        logs::append("zapret", &format!("Restarted strategy after update: {bat}"));
    }
    Ok(())
}

fn wait_for_stable_winws() -> Result<(), String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
    let mut running_since: Option<std::time::Instant> = None;
    while std::time::Instant::now() < deadline {
        if super::process::winws_running() {
            let since = running_since.get_or_insert_with(std::time::Instant::now);
            if since.elapsed() >= std::time::Duration::from_secs(4) {
                return Ok(());
            }
        } else if running_since.is_some() {
            return Err("winws.exe exited during the stability check".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Err("winws.exe did not become stable within 6 seconds".into())
}

/// Remove Services: stops/deletes zapret, kills winws, removes WinDivert(14).
#[tauri::command]
pub fn remove_zapret_services(state: State<'_, AppState>) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = state;
        Err("Windows only".into())
    }
    #[cfg(windows)]
    {
        let _guard = super::process::lock_lifecycle();
        ensure_zapret_released(&state, true)?;
        logs::append(
            "zapret",
            "Services removed (zapret, WinDivert, WinDivert14)",
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceSettings {
    pub game_filter_mode: String,
    /// none | loaded | any
    pub ipset_mode: String,
    pub auto_update_check: bool,
    /// disabled | ws-fake | ws-disorder | ws-disorder2
    pub youtube_ws_mode: String,
    /// The active engine's strategies take a YouTube WS mode (FlowSeal 2.0.0+).
    pub youtube_ws_supported: bool,
}

/// IPSet mode is encoded in lists/ipset-all.txt content (service.bat logic):
/// empty file -> "any", dummy 203.0.113.113/32 -> "none", otherwise "loaded".
pub fn ipset_mode() -> String {
    let file = super::engine::active().lists_dir().join("ipset-all.txt");
    let Ok(content) = std::fs::read_to_string(&file) else {
        return "none".into();
    };
    let lines: Vec<&str> = content.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        "any".into()
    } else if lines.iter().any(|l| l.trim() == IPSET_DUMMY) {
        "none".into()
    } else {
        "loaded".into()
    }
}

#[tauri::command]
pub fn get_service_settings() -> ServiceSettings {
    let engine = super::engine::active();
    ServiceSettings {
        game_filter_mode: strategy::game_filter().mode,
        ipset_mode: ipset_mode(),
        auto_update_check: engine.utils_dir().join("check_updates.enabled").exists(),
        youtube_ws_mode: strategy::youtube_ws_mode_for(engine),
        youtube_ws_supported: strategy::youtube_ws_supported(engine),
    }
}

#[tauri::command]
pub fn set_youtube_ws(mode: String) -> Result<(), String> {
    strategy::set_youtube_ws_mode(&mode)?;
    logs::append(
        "zapret",
        &format!("YouTube WS -> {mode} (restart zapret to apply)"),
    );
    Ok(())
}

#[tauri::command]
pub fn set_game_filter(mode: String) -> Result<(), String> {
    strategy::set_game_filter_mode(&mode)?;
    logs::append(
        "zapret",
        &format!("Game filter -> {mode} (restart zapret to apply)"),
    );
    Ok(())
}

#[tauri::command]
pub fn set_ipset_mode(mode: String) -> Result<(), String> {
    let lists = super::engine::active().lists_dir();
    std::fs::create_dir_all(&lists).map_err(|e| e.to_string())?;
    let file = lists.join("ipset-all.txt");
    let backup = lists.join("ipset-all.txt.backup");
    let current = ipset_mode();
    if current == mode {
        return Ok(());
    }

    match mode.as_str() {
        "none" => {
            if current == "loaded" && file.exists() {
                let _ = std::fs::remove_file(&backup);
                std::fs::rename(&file, &backup).map_err(|e| e.to_string())?;
            }
            std::fs::write(&file, format!("{IPSET_DUMMY}\r\n")).map_err(|e| e.to_string())?;
        }
        "any" => {
            if current == "loaded" && file.exists() {
                let _ = std::fs::remove_file(&backup);
                std::fs::rename(&file, &backup).map_err(|e| e.to_string())?;
            }
            std::fs::write(&file, "").map_err(|e| e.to_string())?;
        }
        "loaded" => {
            if backup.exists() {
                let _ = std::fs::remove_file(&file);
                std::fs::rename(&backup, &file).map_err(|e| e.to_string())?;
            } else {
                return Err("no_backup".into());
            }
        }
        _ => return Err(format!("unknown ipset mode: {mode}")),
    }
    logs::append(
        "zapret",
        &format!("IPSet filter -> {mode} (restart zapret to apply)"),
    );
    Ok(())
}

#[tauri::command]
pub fn set_auto_update_check(enabled: bool) -> Result<(), String> {
    let utils = super::engine::active().utils_dir();
    std::fs::create_dir_all(&utils).map_err(|e| e.to_string())?;
    let flag = utils.join("check_updates.enabled");
    if enabled {
        std::fs::write(&flag, "ENABLED\r\n").map_err(|e| e.to_string())?;
    } else if flag.exists() {
        std::fs::remove_file(&flag).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Update IPSet List: downloads .service/ipset-service.txt into ipset-all.txt.
#[tauri::command]
pub async fn update_ipset_list() -> Result<(), String> {
    let body = download_flowseal_file("ipset-service.txt").await?;
    if !body.lines().any(|line| line.trim().contains('/')) {
        return Err("downloaded IPSet list contains no network entries".into());
    }
    let lists = super::engine::active().lists_dir();
    std::fs::create_dir_all(&lists).map_err(|e| e.to_string())?;
    let destination = if ipset_mode() == "loaded" {
        lists.join("ipset-all.txt")
    } else {
        // Keep the selected none/any mode intact while refreshing its saved list.
        lists.join("ipset-all.txt.backup")
    };
    std::fs::write(destination, body).map_err(|e| e.to_string())?;
    logs::append(
        "zapret",
        "IPSet list refreshed from Flowseal (filter mode preserved)",
    );
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostsCheck {
    pub up_to_date: bool,
    /// Downloaded reference file (kept for manual merge, like service.bat)
    pub temp_file: String,
    pub hosts_file: String,
}

/// Update Hosts File: downloads the reference hosts and checks whether its
/// first/last lines are present in the system hosts file. Like service.bat,
/// we do not patch hosts automatically — the user merges manually.
#[tauri::command]
pub async fn check_hosts_file() -> Result<HostsCheck, String> {
    let body = download_flowseal_file("hosts").await?;

    let temp_file = paths::tmp_dir().join("zapret_hosts.txt");
    std::fs::create_dir_all(paths::tmp_dir()).map_err(|e| e.to_string())?;
    std::fs::write(&temp_file, &body).map_err(|e| e.to_string())?;

    #[cfg(windows)]
    let hosts_path = crate::util::windows_directory()
        .map_err(|e| format!("cannot resolve Windows directory: {e}"))?
        .join("System32/drivers/etc/hosts")
        .to_string_lossy()
        .into_owned();
    #[cfg(not(windows))]
    let hosts_path = "/etc/hosts".to_string();
    let hosts = std::fs::read_to_string(&hosts_path).unwrap_or_default();

    let up_to_date = hosts_are_current(&hosts, &body);

    Ok(HostsCheck {
        up_to_date,
        temp_file: temp_file.to_string_lossy().to_string(),
        hosts_file: hosts_path,
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostsUpdateResult {
    pub backup_file: String,
    pub entries_added: usize,
    pub unrelated_lines_preserved: usize,
}

/// Merges Flowseal's current hosts entries while retaining unrelated user
/// records. Existing entries for Flowseal-owned hostnames are replaced, and
/// the original system file is backed up before it is changed.
#[tauri::command]
pub async fn update_hosts_file() -> Result<HostsUpdateResult, String> {
    #[cfg(not(windows))]
    return Err("Windows only".into());
    #[cfg(windows)]
    {
        if !crate::admin::is_admin() {
            return Err("administrator_required".into());
        }
        let remote = download_flowseal_file("hosts").await?;
        let hosts_path = crate::util::windows_directory()
            .map_err(|e| format!("cannot resolve Windows directory: {e}"))?
            .join("System32/drivers/etc/hosts");
        let current = std::fs::read_to_string(&hosts_path).map_err(|e| e.to_string())?;
        let managed: HashSet<String> = host_records(&remote)
            .into_iter()
            .map(|(_, host)| host)
            .collect();
        let mut lines = Vec::new();
        let mut in_block = false;
        let mut preserved = 0usize;
        for line in current.lines() {
            let trimmed = line.trim();
            if trimmed.eq_ignore_ascii_case(HOSTS_BLOCK_START) {
                in_block = true;
                continue;
            }
            if trimmed.eq_ignore_ascii_case(HOSTS_BLOCK_END) {
                in_block = false;
                continue;
            }
            if in_block {
                continue;
            }
            let fields = line
                .split('#')
                .next()
                .unwrap_or_default()
                .split_whitespace()
                .collect::<Vec<_>>();
            if fields.len() < 2 {
                lines.push(line.to_string());
                preserved += 1;
                continue;
            }
            let address = fields[0];
            let retained: Vec<&str> = fields[1..]
                .iter()
                .copied()
                .filter(|host| !managed.contains(&host.to_ascii_lowercase()))
                .collect();
            if retained.is_empty() {
                continue;
            }
            lines.push(format!("{address}\t{}", retained.join(" ")));
            preserved += 1;
        }
        while lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(HOSTS_BLOCK_START.into());
        lines.extend(remote.lines().map(str::to_string));
        lines.push(HOSTS_BLOCK_END.into());
        let merged = format!("{}\r\n", lines.join("\r\n"));

        let backup = hosts_path.with_file_name(format!(
            "hosts.easyzapret-{}.bak",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        ));
        std::fs::copy(&hosts_path, &backup).map_err(|e| format!("hosts backup failed: {e}"))?;
        if let Err(error) = std::fs::write(&hosts_path, merged) {
            let _ = std::fs::copy(&backup, &hosts_path);
            return Err(format!("hosts update failed: {error}"));
        }
        logs::append(
            "zapret",
            &format!(
                "Flowseal hosts entries updated; backup saved to {}",
                backup.display()
            ),
        );
        Ok(HostsUpdateResult {
            backup_file: backup.to_string_lossy().into_owned(),
            entries_added: host_records(&remote).len(),
            unrelated_lines_preserved: preserved,
        })
    }
}

#[tauri::command]
pub fn open_hosts_folder() -> Result<(), String> {
    #[cfg(not(windows))]
    {
        Err("Windows only".into())
    }
    #[cfg(windows)]
    {
        let windows = crate::util::windows_directory()
            .map_err(|e| format!("cannot resolve Windows directory: {e}"))?;
        let explorer = windows.join("explorer.exe");
        let folder = windows.join("System32/drivers/etc");
        crate::util::hidden_command(&explorer.to_string_lossy())
            .arg(folder)
            .spawn()
            .map_err(|e| format!("failed to open hosts directory: {e}"))?;
        Ok(())
    }
}

const ACTIVE_DISCORD_FAKE: &str = "ACTIVE_DISCORD_UDP.bin";
const ACTIVE_GAME_FAKE: &str = "ACTIVE_GAME_UDP.bin";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveFakesStatus {
    /// Available `.bin` basenames in `bin/` (without extension), excluding ACTIVE_*.
    pub files: Vec<String>,
    /// Basename that currently matches ACTIVE_DISCORD_UDP.bin, if any.
    pub discord_current: Option<String>,
    /// Basename that currently matches ACTIVE_GAME_UDP.bin, if any.
    pub game_current: Option<String>,
}

fn list_fake_bin_names(bin: &std::path::Path) -> Result<Vec<String>, String> {
    if !bin.is_dir() {
        return Err("bin folder not found".into());
    }
    let mut names = Vec::new();
    for entry in std::fs::read_dir(bin).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        if !ext.eq_ignore_ascii_case("bin") {
            continue;
        }
        if stem.to_ascii_uppercase().starts_with("ACTIVE_") {
            continue;
        }
        names.push(stem.to_string());
    }
    names.sort_by_key(|a| a.to_ascii_lowercase());
    Ok(names)
}

fn match_active_fake(
    bin: &std::path::Path,
    active_name: &str,
    candidates: &[String],
) -> Option<String> {
    let active = bin.join(active_name);
    let Ok(active_bytes) = std::fs::read(&active) else {
        return None;
    };
    for name in candidates {
        let path = bin.join(format!("{name}.bin"));
        if let Ok(bytes) = std::fs::read(&path) {
            if bytes == active_bytes {
                return Some(name.clone());
            }
        }
    }
    None
}

/// Lists replaceable fake `.bin` files and which ACTIVE_* slots they currently match.
/// Mirrors FlowSeal service.bat menu item 7.
#[tauri::command]
pub fn get_active_fakes() -> Result<ActiveFakesStatus, String> {
    let bin = super::engine::active().bin_dir();
    let files = list_fake_bin_names(&bin)?;
    let discord_current = match_active_fake(&bin, ACTIVE_DISCORD_FAKE, &files);
    let game_current = match_active_fake(&bin, ACTIVE_GAME_FAKE, &files);
    Ok(ActiveFakesStatus {
        files,
        discord_current,
        game_current,
    })
}

/// Replaces `ACTIVE_DISCORD_UDP.bin` or `ACTIVE_GAME_UDP.bin` with a chosen fake file.
/// `kind` is `discord` or `game`; `file` is the basename without `.bin`.
#[tauri::command]
pub fn set_active_fake(kind: String, file: String) -> Result<ActiveFakesStatus, String> {
    let bin = super::engine::active().bin_dir();
    let files = list_fake_bin_names(&bin)?;
    let stem = file
        .trim()
        .trim_end_matches(".bin")
        .trim_end_matches(".BIN");
    if stem.is_empty() || !files.iter().any(|f| f.eq_ignore_ascii_case(stem)) {
        return Err("invalid fake file".into());
    }
    let source = bin.join(format!("{stem}.bin"));
    if !source.is_file() {
        return Err("fake file not found".into());
    }
    let active_name = match kind.as_str() {
        "discord" => ACTIVE_DISCORD_FAKE,
        "game" => ACTIVE_GAME_FAKE,
        _ => return Err(format!("unknown fake kind: {kind}")),
    };
    let dest = bin.join(active_name);
    let _ = std::fs::remove_file(&dest);
    std::fs::copy(&source, &dest).map_err(|e| format!("failed to replace active fake: {e}"))?;
    logs::append(
        "zapret",
        &format!("Active fake {active_name} <- {stem}.bin (restart zapret to apply)"),
    );
    get_active_fakes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_reg_image_path_with_spaces() {
        let output = r#"
HKEY_LOCAL_MACHINE\System\CurrentControlSet\Services\zapret
    ImagePath    REG_EXPAND_SZ    "C:\Program Files\EasyZapret\zapret2\bin\winws2.exe" --chdir --name="GameFilter UDP"
"#;
        assert_eq!(
            parse_reg_sz_value(output).as_deref(),
            Some(
                "\"C:\\Program Files\\EasyZapret\\zapret2\\bin\\winws2.exe\" --chdir --name=\"GameFilter UDP\""
            )
        );
    }

    #[test]
    fn parses_queryex_running_pid() {
        let output = r#"
SERVICE_NAME: zapret
        TYPE               : 10  WIN32_OWN_PROCESS
        STATE              : 4  RUNNING
        WIN32_EXIT_CODE    : 0  (0x0)
        PID                : 4321
        FLAGS              :
"#;
        assert_eq!(
            parse_sc_queryex(output),
            (Some("RUNNING".into()), Some(4321))
        );
    }

    #[test]
    fn detects_service_marked_for_deletion() {
        assert!(marked_for_deletion(
            "[SC] CreateService FAILED 1072: The specified service has been marked for deletion."
        ));
        assert!(marked_for_deletion(
            "Ошибка: указанная служба помечена на удаление."
        ));
        assert!(!marked_for_deletion("The service is running"));
    }

    #[test]
    fn managed_service_must_live_under_the_data_dir() {
        let root = Path::new("C:\\EasyZapret");
        assert!(path_is_under(
            "C:\\EasyZapret\\zapret2\\bin\\winws2.exe",
            root
        ));
        assert!(!path_is_under("C:\\EasyZapret2\\bin\\winws.exe", root));
        assert!(!path_is_under("D:\\zapret\\bin\\winws.exe", root));
    }
}
