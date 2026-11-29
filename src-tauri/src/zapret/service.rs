use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use tauri::State;

#[cfg(windows)]
use crate::util::run_capture;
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
            let list = paths::zapret_lists_dir();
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
    /// winws.exe process is alive (either our child or external)
    pub running: bool,
    /// Strategy we started manually in this session
    pub current_strategy: Option<String>,
    pub service_installed: bool,
    pub service_state: Option<String>,
    /// Strategy name stored in the registry by Install Service
    pub service_strategy: Option<String>,
    pub windivert_state: Option<String>,
    pub windivert_sys_present: bool,
}

#[cfg(windows)]
use windows_sys::Win32::System::Services::*;

#[cfg(windows)]
struct ServiceHandle(SC_HANDLE);

#[cfg(windows)]
impl Drop for ServiceHandle {
    fn drop(&mut self) {
        unsafe { CloseServiceHandle(self.0) };
    }
}

#[cfg(windows)]
impl ServiceHandle {
    fn manager() -> Result<Self, u32> {
        let raw = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
        if raw.is_null() {
            Err(unsafe { windows_sys::Win32::Foundation::GetLastError() })
        } else {
            Ok(Self(raw))
        }
    }

    fn open(&self, name: &str, access: u32) -> Result<Option<Self>, u32> {
        let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let raw = unsafe { OpenServiceW(self.0, name.as_ptr(), access) };
        if raw.is_null() {
            let error = unsafe { windows_sys::Win32::Foundation::GetLastError() };
            if error == windows_sys::Win32::Foundation::ERROR_SERVICE_DOES_NOT_EXIST {
                Ok(None)
            } else {
                Err(error)
            }
        } else {
            Ok(Some(Self(raw)))
        }
    }
}

/// Service state is a numeric SCM value, independent of the Windows UI language.
pub fn query_service_state(name: &str) -> Option<String> {
    #[cfg(not(windows))]
    {
        let _ = name;
        None
    }
    #[cfg(windows)]
    {
        let service = ServiceHandle::manager()
            .ok()?
            .open(name, SERVICE_QUERY_STATUS)
            .ok()??;
        let mut status = unsafe { std::mem::zeroed() };
        if unsafe { QueryServiceStatus(service.0, &mut status) } == 0 {
            return None;
        }
        let state = match status.dwCurrentState {
            SERVICE_STOPPED => "STOPPED",
            SERVICE_START_PENDING => "START_PENDING",
            SERVICE_STOP_PENDING => "STOP_PENDING",
            SERVICE_RUNNING => "RUNNING",
            SERVICE_CONTINUE_PENDING => "CONTINUE_PENDING",
            SERVICE_PAUSE_PENDING => "PAUSE_PENDING",
            SERVICE_PAUSED => "PAUSED",
            _ => "UNKNOWN",
        };
        Some(state.into())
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

/// Starts an already installed zapret service without recreating it or
/// changing the strategy stored in its service command line.
pub fn start_installed_service() -> Result<(), String> {
    let _transition = crate::vpn::without_vpn()?;
    #[cfg(not(windows))]
    {
        Err("Windows only".into())
    }
    #[cfg(windows)]
    {
        let Some(state) = query_service_state("zapret") else {
            return Err("zapret service is not installed".into());
        };
        if state == "RUNNING" {
            return Ok(());
        }
        tcp_enable();
        let (ok, out) = run_capture("sc", &["start", "zapret"]);
        if !ok && query_service_state("zapret").as_deref() != Some("RUNNING") {
            return Err(format!("failed to start zapret service: {}", out.trim()));
        }
        logs::append("zapret", "Installed zapret service started");
        Ok(())
    }
}

/// Stops the installed service and its driver while keeping the service
/// registration intact, so the main power button can start it again later.
pub fn stop_installed_service(state: &AppState) -> Result<(), String> {
    ensure_zapret_released(state, false);
    if query_service_state("zapret").as_deref() == Some("RUNNING") {
        Err("zapret service did not stop".into())
    } else {
        logs::append("zapret", "Installed zapret service stopped");
        Ok(())
    }
}

#[tauri::command]
pub fn zapret_status(state: State<'_, AppState>) -> ZapretStatus {
    let service_state = query_service_state("zapret");
    ZapretStatus {
        running: super::process::winws_running(),
        current_strategy: crate::util::lock_mutex(&state.current_strategy).clone(),
        service_installed: service_state.is_some(),
        service_state,
        service_strategy: registry_strategy(),
        windivert_state: query_service_state("WinDivert"),
        windivert_sys_present: paths::zapret_bin_dir().join("WinDivert64.sys").exists(),
    }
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

/// Install Service: parity with service.bat — parse strategy args, recreate
/// the "zapret" service with start=auto and remember the strategy in registry.
#[tauri::command]
pub fn install_zapret_service(strategy_file: String) -> Result<(), String> {
    let _transition = crate::vpn::without_vpn()?;
    #[cfg(not(windows))]
    {
        let _ = strategy_file;
        Err("Windows only".into())
    }
    #[cfg(windows)]
    {
        strategy::ensure_user_lists().map_err(|e| format!("failed to create user lists: {e}"))?;
        let args = strategy::winws_args(&strategy_file)?;
        tcp_enable();

        let exe = paths::zapret_bin_dir().join("winws.exe");
        let bin_path = format!(
            "\"{}\" {}",
            exe.display(),
            strategy::service_args_string(&args)
        );

        let _ = run_capture("net", &["stop", "zapret"]);
        let _ = run_capture("sc", &["delete", "zapret"]);

        let (ok, out) = run_capture(
            "sc",
            &[
                "create",
                "zapret",
                "binPath=",
                &bin_path,
                "DisplayName=",
                "zapret",
                "start=",
                "auto",
            ],
        );
        if !ok {
            return Err(format!("sc create failed: {}", out.trim()));
        }
        let _ = run_capture(
            "sc",
            &["description", "zapret", "Zapret DPI bypass software"],
        );
        let (started, start_out) = run_capture("sc", &["start", "zapret"]);

        let strategy_name = strategy_file.trim_end_matches(".bat");
        let _ = run_capture(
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

        logs::append(
            "zapret",
            &format!("Service installed with strategy: {strategy_name}"),
        );
        if !started {
            return Err(format!(
                "service created but failed to start: {}",
                start_out.trim()
            ));
        }
        Ok(())
    }
}

/// Kills winws and stops WinDivert. When `delete_services` is true, also
/// removes the zapret / WinDivert SCM entries so nothing can respawn winws
/// while zapret/bin files are being replaced (mirrors installer hooks.nsh).
pub fn ensure_zapret_released(state: &AppState, delete_services: bool) {
    #[cfg(windows)]
    {
        for _ in 0..3 {
            let _ = run_capture("net", &["stop", "zapret"]);
            std::thread::sleep(std::time::Duration::from_millis(350));
        }
    }

    super::process::stop(state);
    super::process::force_kill_winws();

    #[cfg(windows)]
    {
        if delete_services {
            let _ = run_capture("sc", &["delete", "zapret"]);
        }
        for name in ["WinDivert", "WinDivert14"] {
            let _ = run_capture("net", &["stop", name]);
            let _ = run_capture("sc", &["stop", name]);
            if delete_services {
                let _ = run_capture("sc", &["delete", name]);
            }
        }
        super::process::force_kill_winws();
        super::process::wait_for_winws_exit(std::time::Duration::from_secs(6));
    }

    #[cfg(not(windows))]
    {
        let _ = delete_services;
    }
}

/// Snapshot of how zapret was running before an update, so the previous
/// state can be restored once the new files are in place.
pub struct ZapretRunState {
    pub manual_strategy: Option<String>,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub service_installed: bool,
    /// Only consulted on Windows.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub service_was_running: bool,
}

/// Fully stops zapret so its files can be replaced during an update.
pub fn stop_for_update(state: &AppState) -> ZapretRunState {
    #[cfg(windows)]
    let service_installed = query_service_state("zapret").is_some();
    #[cfg(not(windows))]
    let service_installed = false;

    #[cfg(windows)]
    let service_was_running = query_service_state("zapret").as_deref() == Some("RUNNING");
    #[cfg(not(windows))]
    let service_was_running = false;

    let manual_was_running = !service_installed && super::process::winws_running();
    let manual_strategy = if manual_was_running {
        state
            .current_strategy
            .lock()
            .unwrap()
            .clone()
            .or_else(|| crate::settings::load().selected_strategy)
            .or_else(|| Some("general.bat".into()))
    } else {
        None
    };

    // The service points at the same C:\\EasyZapret path after the swap, so
    // deleting and recreating it only adds failure modes and can destroy a
    // service installed outside EasyZapret. Stopping it is sufficient.
    ensure_zapret_released(state, false);
    logs::append(
        "zapret",
        "Stopped zapret for update (service registration preserved)",
    );
    ZapretRunState {
        manual_strategy,
        service_installed,
        service_was_running,
    }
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
    if let Some(bat) = &prev.manual_strategy {
        super::process::start_strategy(state, bat)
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
        ensure_zapret_released(&state, true);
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
}

/// IPSet mode is encoded in lists/ipset-all.txt content (service.bat logic):
/// empty file -> "any", dummy 203.0.113.113/32 -> "none", otherwise "loaded".
pub fn ipset_mode() -> String {
    let file = paths::zapret_lists_dir().join("ipset-all.txt");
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
    ServiceSettings {
        game_filter_mode: strategy::game_filter().mode,
        ipset_mode: ipset_mode(),
        auto_update_check: paths::zapret_utils_dir()
            .join("check_updates.enabled")
            .exists(),
    }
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
    let lists = paths::zapret_lists_dir();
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
    let utils = paths::zapret_utils_dir();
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
    let lists = paths::zapret_lists_dir();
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
    let bin = paths::zapret_bin_dir();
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
    let bin = paths::zapret_bin_dir();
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

/// Removes only zapret and the two WinDivert services it uses.
#[cfg(windows)]
pub fn remove_for_vpn(state: &AppState) -> Result<(), String> {
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{
        ERROR_SERVICE_CANNOT_ACCEPT_CTRL, ERROR_SERVICE_MARKED_FOR_DELETE, ERROR_SERVICE_NOT_ACTIVE,
    };

    fn report(name: &str, error: impl std::fmt::Display) -> String {
        logs::error("vpn", &format!("Could not remove {name}: {error}"));
        "vpn_zapret_remove_failed".into()
    }

    fn stop_delete(manager: &ServiceHandle, name: &str) -> Result<(), String> {
        // DELETE is a standard access right defined by the Windows service API.
        const DELETE: u32 = 0x0001_0000;
        let handle = match manager.open(name, SERVICE_STOP | DELETE) {
            Ok(Some(handle)) => handle,
            Ok(None) | Err(ERROR_SERVICE_MARKED_FOR_DELETE) => return Ok(()),
            Err(error) => return Err(report(name, error)),
        };
        let mut status = unsafe { std::mem::zeroed() };
        let stopped = unsafe { ControlService(handle.0, SERVICE_CONTROL_STOP, &mut status) };
        if stopped == 0 {
            let error = unsafe { windows_sys::Win32::Foundation::GetLastError() };
            if !matches!(
                error,
                ERROR_SERVICE_NOT_ACTIVE | ERROR_SERVICE_CANNOT_ACCEPT_CTRL
            ) {
                return Err(report(name, error));
            }
        }
        let deleted = unsafe { DeleteService(handle.0) };
        if deleted == 0 {
            let error = unsafe { windows_sys::Win32::Foundation::GetLastError() };
            if error != ERROR_SERVICE_MARKED_FOR_DELETE {
                return Err(report(name, error));
            }
        }
        Ok(())
    }

    const SERVICES: [&str; 3] = ["zapret", "WinDivert", "WinDivert14"];
    let manager = ServiceHandle::manager().map_err(|error| report("SCM", error))?;
    stop_delete(&manager, SERVICES[0])?;
    super::process::stop(state);
    if super::process::winws_running() {
        super::process::wait_for_winws_exit(Duration::from_secs(3));
    }
    for name in &SERVICES[1..] {
        stop_delete(&manager, name)?;
    }
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        let mut pending = None;
        for name in SERVICES {
            match manager.open(name, SERVICE_QUERY_STATUS) {
                Ok(None) => {}
                Ok(Some(_)) | Err(ERROR_SERVICE_MARKED_FOR_DELETE) => pending = Some(name),
                Err(error) => return Err(report(name, error)),
            }
        }
        let winws = crate::util::process_snapshot()
            .ok_or_else(|| report("winws.exe", "process list unavailable"))?
            .processes()
            .values()
            .any(|process| {
                process
                    .name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case("winws.exe")
            });
        if pending.is_none() && !winws {
            logs::append("vpn", "Zapret and WinDivert services are absent");
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(report(
                pending.unwrap_or("winws.exe"),
                "still present after stop and removal",
            ));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[cfg(not(windows))]
pub fn remove_for_vpn(_state: &AppState) -> Result<(), String> {
    Err("vpn_windows_only".into())
}

#[cfg(all(windows, test))]
#[test]
fn service_state_uses_native_status_on_windows() {
    assert_eq!(query_service_state("RpcSs").as_deref(), Some("RUNNING"));
    assert_eq!(query_service_state("EasyZapret-Test-Absent-42d2837e"), None);
}
