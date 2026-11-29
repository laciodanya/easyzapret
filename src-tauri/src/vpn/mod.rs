mod config;
mod core;
mod import;
mod storage;
#[cfg(test)]
mod tests;
mod types;

pub use types::VpnStatus;

use serde_json::Value;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{atomic::Ordering, Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Manager, State};

use self::core::Core;
use crate::{logs, paths, util, AppState};
use types::*;

pub(crate) static OPERATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Default)]
struct Runtime {
    cores: Vec<Core>,
    active: Option<Store>,
    mode: Option<Mode>,
    error: Option<String>,
    files: Vec<std::path::PathBuf>,
    interface_index: Option<u32>,
}

fn runtime() -> &'static Mutex<Runtime> {
    static RUNTIME: OnceLock<Mutex<Runtime>> = OnceLock::new();
    RUNTIME.get_or_init(|| Mutex::new(Runtime::default()))
}

pub fn installed() -> bool {
    paths::vpn_dir().join("sing-box.exe").is_file() && paths::vpn_dir().join("xray.exe").is_file()
}

pub(crate) fn without_vpn() -> Result<MutexGuard<'static, ()>, String> {
    let transition = util::lock_mutex(&crate::NETWORK_TRANSITION);
    if !util::lock_mutex(runtime()).cores.is_empty() {
        return Err("vpn_disconnect_first".into());
    }
    Ok(transition)
}

pub fn quick_status() -> VpnStatus {
    let runtime = util::lock_mutex(runtime());
    VpnStatus {
        installed: installed(),
        running: !runtime.cores.is_empty(),
        mode: runtime
            .mode
            .clone()
            .unwrap_or_else(|| VpnSettings::default().mode),
        active_profile: runtime
            .active
            .as_ref()
            .and_then(|s| s.selected_profile.clone()),
        error: runtime.error.clone(),
    }
}

fn details(store: &Store) -> VpnDetails {
    VpnDetails {
        status: quick_status(),
        settings: store.settings.clone(),
        selected_profile: store.selected_profile.clone(),
        profiles: store.profiles.iter().map(Profile::info).collect(),
        subscriptions: store
            .subscriptions
            .iter()
            .map(|s| SubscriptionInfo {
                id: s.id.clone(),
                name: s.name.clone(),
                updated_at: s.updated_at.clone(),
                host: reqwest::Url::parse(&s.url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_owned))
                    .unwrap_or_default(),
            })
            .collect(),
    }
}

fn selected(store: &Store) -> Result<&Profile, String> {
    store
        .profiles
        .iter()
        .find(|p| Some(&p.id) == store.selected_profile.as_ref())
        .ok_or("vpn_select_profile".into())
}

fn runtime_file(suffix: &str) -> std::path::PathBuf {
    paths::vpn_dir().join(format!("runtime-{}-{suffix}.json", std::process::id()))
}

fn write_config(path: &std::path::Path, config: &Value) -> Result<(), String> {
    util::atomic_write(
        path,
        &serde_json::to_vec(config).map_err(|_| "vpn_invalid_json")?,
    )
}

fn check_configuration(store: &Store, suffix: &str) -> Result<Vec<std::path::PathBuf>, String> {
    if !installed() {
        return Err("vpn_not_installed".into());
    }
    let profile = selected(store)?;
    let sing = runtime_file(&format!("sing-box{suffix}"));
    let xray = runtime_file(&format!("xray{suffix}"));
    let mut files = vec![sing.clone()];
    let result = (|| {
        write_config(&sing, &config::build(&store.settings, profile)?)?;
        Core::validate("sing-box.exe", &sing)?;
        if profile.engine == "xray" {
            files.push(xray.clone());
            write_config(&xray, &config::xray_config(&store.settings, profile))?;
            Core::validate("xray.exe", &xray)?;
        }
        Ok(files.clone())
    })();
    if result.is_err() {
        for file in files {
            let _ = std::fs::remove_file(file);
        }
    }
    result
}

// Both local inbounds support SOCKS5 with no authentication. A responding
// listener is ready to serve clients even when a public connectivity test is blocked.
fn proxy_ready(port: u16) -> bool {
    let timeout = Duration::from_millis(150);
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, timeout) else {
        return false;
    };
    let mut reply = [0; 2];
    stream.set_read_timeout(Some(timeout)).is_ok()
        && stream.set_write_timeout(Some(timeout)).is_ok()
        && stream.write_all(&[5, 1, 0]).is_ok()
        && stream.read_exact(&mut reply).is_ok()
        && reply == [5, 0]
}

fn start(state: &AppState, store: &Store) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("vpn_windows_only".into());
    }
    let _transition = util::lock_mutex(&crate::NETWORK_TRANSITION);
    if state.tests_running.load(Ordering::SeqCst) {
        return Err("vpn_zapret_tests_running".into());
    }
    let profile = selected(store)?;
    let files = check_configuration(store, "")?;
    let mut tunnel_spawned = false;
    let result = (|| {
        let ports = if profile.engine == "xray" {
            vec![store.settings.local_port, store.settings.local_port + 1]
        } else {
            vec![store.settings.local_port]
        };
        // Retain reservations until all ports have been checked.
        let reservations: Result<Vec<_>, _> = ports
            .iter()
            .map(|p| TcpListener::bind(("127.0.0.1", *p)))
            .collect();
        let reservations = reservations.map_err(|error| {
            logs::error(
                "vpn",
                &format!("Could not reserve local proxy ports {ports:?}: {error}"),
            );
            "vpn_port_in_use"
        })?;
        crate::warp::disconnect_for_vpn(state)?;
        crate::zapret::service::remove_for_vpn(state)?;
        crate::refresh_status_cache(true);
        drop(reservations);
        let mut cores = Vec::new();
        if profile.engine == "xray" {
            cores.push(Core::spawn(
                "xray.exe",
                &["run", "-config"],
                &runtime_file("xray"),
            )?);
        }
        cores.push(Core::spawn(
            "sing-box.exe",
            &["run", "-c"],
            &runtime_file("sing-box"),
        )?);
        tunnel_spawned = store.settings.mode != Mode::Proxy;
        // First-time driver installation can take longer than opening a loopback port.
        let deadline =
            std::time::Instant::now() + Duration::from_secs(if tunnel_spawned { 25 } else { 8 });
        let interface_index = loop {
            for core in &mut cores {
                core.ensure_running()?;
            }
            let ready = ports.iter().all(|port| proxy_ready(*port));
            if ready {
                if !tunnel_spawned {
                    break None;
                }
                if let Some(index) = tunnel_interface()? {
                    break Some(index);
                }
            }
            if std::time::Instant::now() >= deadline {
                return Err(if ready {
                    "vpn_tunnel_missing"
                } else {
                    "vpn_start_timeout"
                }
                .into());
            }
            std::thread::sleep(Duration::from_millis(150));
        };
        for core in &mut cores {
            core.ensure_running()?;
        }
        let mut runtime = util::lock_mutex(runtime());
        runtime.cores = cores;
        runtime.mode = Some(store.settings.mode.clone());
        runtime.active = Some(store.clone());
        runtime.files = files.clone();
        runtime.error = None;
        runtime.interface_index = interface_index;
        logs::append("vpn", "VPN started");
        Ok(())
    })();
    if result.is_err() {
        for file in files {
            let _ = std::fs::remove_file(file);
        }
        if tunnel_spawned {
            let _ = cleanup_tunnel_routes(None);
        }
    }
    result
}

pub fn shutdown() -> Result<(), String> {
    let _transition = util::lock_mutex(&crate::NETWORK_TRANSITION);
    let (cores, files, interface_index) = {
        let mut runtime = util::lock_mutex(runtime());
        runtime.active = None;
        (
            std::mem::take(&mut runtime.cores),
            std::mem::take(&mut runtime.files),
            runtime.interface_index.take(),
        )
    };
    drop(cores);
    let routes = if interface_index.is_some() {
        cleanup_tunnel_routes(interface_index)
    } else {
        Ok(())
    };
    for file in files {
        let _ = std::fs::remove_file(file);
    }
    routes?;
    logs::append("vpn", "VPN stopped");
    Ok(())
}

#[cfg(windows)]
fn interface_index(alias: &str) -> Result<Option<u32>, String> {
    use windows_sys::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_INVALID_PARAMETER, ERROR_NOT_FOUND, NO_ERROR,
    };
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        ConvertInterfaceAliasToLuid, ConvertInterfaceLuidToIndex,
    };

    let alias: Vec<u16> = alias.encode_utf16().chain(Some(0)).collect();
    let mut luid = unsafe { std::mem::zeroed() };
    let status = unsafe { ConvertInterfaceAliasToLuid(alias.as_ptr(), &mut luid) };
    match status {
        // The alias does not exist yet during adapter creation.
        ERROR_INVALID_PARAMETER | ERROR_NOT_FOUND | ERROR_FILE_NOT_FOUND => return Ok(None),
        NO_ERROR => {}
        _ => {
            logs::error(
                "vpn",
                &format!("Could not look up adapter alias (Windows {status})"),
            );
            return Err("vpn_tunnel_query_failed".into());
        }
    }
    let mut index = 0;
    let status = unsafe { ConvertInterfaceLuidToIndex(&luid, &mut index) };
    if status == NO_ERROR {
        Ok(Some(index))
    } else if status == ERROR_NOT_FOUND || status == ERROR_FILE_NOT_FOUND {
        Ok(None)
    } else {
        logs::error(
            "vpn",
            &format!("Could not look up adapter index (Windows {status})"),
        );
        Err("vpn_tunnel_query_failed".into())
    }
}

#[cfg(windows)]
fn tunnel_interface() -> Result<Option<u32>, String> {
    interface_index(config::TUN_NAME)
}

#[cfg(not(windows))]
fn tunnel_interface() -> Result<Option<u32>, String> {
    Ok(None)
}

#[cfg(windows)]
fn cleanup_tunnel_routes(index: Option<u32>) -> Result<(), String> {
    // Wintun normally removes its routes along with the adapter.
    let Some(current) = tunnel_interface()? else {
        return Ok(());
    };
    if index.is_some_and(|expected| expected != current) {
        return Ok(());
    }
    let script = format!("$ErrorActionPreference='Stop'; Get-NetRoute -InterfaceIndex {current} -ErrorAction SilentlyContinue | Where-Object {{ $_.InterfaceAlias -eq '{}' }} | Remove-NetRoute -Confirm:$false -ErrorAction Stop",config::TUN_NAME);
    let (ok, _) = util::run_capture_timeout(
        "powershell",
        &["-NoProfile", "-NonInteractive", "-Command", &script],
        Duration::from_secs(8),
    );
    if ok {
        Ok(())
    } else {
        Err("vpn_cleanup_failed".into())
    }
}

#[cfg(not(windows))]
fn cleanup_tunnel_routes(_index: Option<u32>) -> Result<(), String> {
    Ok(())
}

fn apply(state: &AppState, store: Store) -> Result<VpnDetails, String> {
    config::validate_settings(&store.settings)?;
    let previous = util::lock_mutex(runtime()).active.clone();
    if let Some(previous) = previous {
        if store.selected_profile.is_some() {
            // Validate before stopping a working connection.
            for file in check_configuration(&store, "-check")? {
                let _ = std::fs::remove_file(file);
            }
        }
        shutdown()?;
        let result = (|| {
            if store.selected_profile.is_some() {
                start(state, &store)?;
            }
            storage::save(&store)
        })();
        if let Err(error) = result {
            let _ = shutdown();
            if start(state, &previous).is_err() {
                util::lock_mutex(runtime()).error = Some("vpn_restore_failed".into());
                return Err(format!("{error}; vpn_restore_failed"));
            }
            return Err(format!("{error}; vpn_previous_restored"));
        }
    } else {
        storage::save(&store)?;
    }
    util::lock_mutex(runtime()).mode = Some(store.settings.mode.clone());
    Ok(details(&store))
}

#[tauri::command]
pub async fn vpn_details() -> Result<VpnDetails, String> {
    let _operation = OPERATION.lock().await;
    let store = storage::load()?;
    util::lock_mutex(runtime()).mode = Some(store.settings.mode.clone());
    Ok(details(&store))
}

#[tauri::command]
pub async fn vpn_save_settings(
    state: State<'_, AppState>,
    settings: VpnSettings,
) -> Result<VpnDetails, String> {
    let _operation = OPERATION.lock().await;
    let mut store = storage::load()?;
    store.settings = settings;
    apply(&state, store)
}

#[tauri::command]
pub async fn vpn_select_profile(
    state: State<'_, AppState>,
    id: String,
) -> Result<VpnDetails, String> {
    let _operation = OPERATION.lock().await;
    let mut store = storage::load()?;
    if !store.profiles.iter().any(|p| p.id == id) {
        return Err("vpn_select_profile".into());
    }
    store.selected_profile = Some(id);
    apply(&state, store)
}

#[tauri::command]
pub async fn vpn_remove_profile(
    state: State<'_, AppState>,
    id: String,
) -> Result<VpnDetails, String> {
    let _operation = OPERATION.lock().await;
    let mut store = storage::load()?;
    store.profiles.retain(|p| p.id != id);
    if store.selected_profile.as_ref() == Some(&id) {
        store.selected_profile = store.profiles.first().map(|p| p.id.clone());
    }
    apply(&state, store)
}

#[tauri::command]
pub async fn vpn_profile_json(id: String) -> Result<String, String> {
    let _operation = OPERATION.lock().await;
    let store = storage::load()?;
    let profile = store
        .profiles
        .iter()
        .find(|p| p.id == id)
        .ok_or("vpn_select_profile")?;
    serde_json::to_string_pretty(&profile.outbound).map_err(|_| "vpn_invalid_json".into())
}

#[tauri::command]
pub async fn vpn_update_profile(
    state: State<'_, AppState>,
    id: String,
    name: String,
    json: String,
) -> Result<VpnDetails, String> {
    let _operation = OPERATION.lock().await;
    let mut store = storage::load()?;
    let profile = store
        .profiles
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or("vpn_select_profile")?;
    let mut parsed = import::parse(&json)?;
    if parsed.len() != 1 {
        return Err("vpn_single_profile_required".into());
    }
    let replacement = parsed.remove(0);
    profile.name = name;
    profile.outbound = replacement.outbound;
    profile.engine = replacement.engine;
    import::validate_profile(profile)?;
    apply(&state, store)
}

async fn fetch_subscription(raw: &str) -> Result<(String, Vec<Profile>), String> {
    let url = reqwest::Url::parse(raw).map_err(|_| "vpn_invalid_subscription")?;
    if !matches!(url.scheme(), "https" | "http") {
        return Err("vpn_invalid_subscription".into());
    }
    let client = reqwest::Client::builder()
        .user_agent("EasyZapret VPN/1.0")
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|_| "vpn_subscription_failed")?;
    let mut response = client
        .get(url.clone())
        .send()
        .await
        .map_err(|_| "vpn_subscription_failed")?;
    if !response.status().is_success() {
        return Err("vpn_subscription_failed".into());
    }
    if response.content_length().unwrap_or_default() > import::MAX_IMPORT_BYTES as u64 {
        return Err("vpn_import_too_large".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "vpn_subscription_failed")?
    {
        if bytes.len() + chunk.len() > import::MAX_IMPORT_BYTES {
            return Err("vpn_import_too_large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let body = String::from_utf8(bytes).map_err(|_| "vpn_invalid_subscription")?;
    let profiles = import::parse(&body)?;
    Ok((url.to_string(), profiles))
}

fn replace_subscription_profiles(store: &mut Store, id: &str, mut profiles: Vec<Profile>) {
    let old: Vec<_> = store
        .profiles
        .iter()
        .filter(|p| p.subscription_id.as_deref() == Some(id))
        .cloned()
        .collect();
    let selected = old
        .iter()
        .find(|p| Some(&p.id) == store.selected_profile.as_ref());
    let mut used = std::collections::HashSet::new();
    for profile in &mut profiles {
        profile.subscription_id = Some(id.into());
        if let Some(previous) = old.iter().find(|p| {
            !used.contains(&p.id) && p.name == profile.name && p.server() == profile.server()
        }) {
            profile.id = previous.id.clone();
            used.insert(previous.id.clone());
        }
    }
    if let Some(selected) = selected {
        store.selected_profile = profiles
            .iter()
            .find(|p| p.id == selected.id)
            .or_else(|| profiles.first())
            .map(|p| p.id.clone());
    }
    store
        .profiles
        .retain(|p| p.subscription_id.as_deref() != Some(id));
    store.profiles.extend(profiles);
}

#[tauri::command]
pub async fn vpn_import(state: State<'_, AppState>, input: String) -> Result<VpnDetails, String> {
    let _operation = OPERATION.lock().await;
    let mut store = storage::load()?;
    let input = input.trim();
    let input = if let Some(raw) = input.strip_prefix("happ://add/") {
        percent_encoding::percent_decode_str(raw)
            .decode_utf8_lossy()
            .into_owned()
    } else {
        input.to_owned()
    };
    if input.starts_with("happ://") {
        return Err("vpn_happ_encrypted_unsupported".into());
    }
    if (input.starts_with("https://") || input.starts_with("http://")) && !input.contains('\n') {
        let (url, profiles) = fetch_subscription(&input).await?;
        let existing = store
            .subscriptions
            .iter()
            .find(|s| s.url == url)
            .map(|s| s.id.clone());
        let id = existing.clone().unwrap_or_else(new_id);
        replace_subscription_profiles(&mut store, &id, profiles);
        if existing.is_none() {
            store.subscriptions.push(Subscription {
                id: id.clone(),
                name: reqwest::Url::parse(&url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_owned))
                    .unwrap_or_else(|| "VPN".into()),
                url,
                updated_at: String::new(),
            });
        }
        if let Some(s) = store.subscriptions.iter_mut().find(|s| s.id == id) {
            s.updated_at = chrono::Utc::now().to_rfc3339();
        }
    } else {
        store.profiles.extend(import::parse(&input)?);
    }
    if store.profiles.len() > 512 {
        return Err("vpn_too_many_profiles".into());
    }
    if store.selected_profile.is_none() {
        store.selected_profile = store.profiles.first().map(|p| p.id.clone());
    }
    apply(&state, store)
}

#[tauri::command]
pub async fn vpn_refresh_subscription(
    state: State<'_, AppState>,
    id: String,
) -> Result<VpnDetails, String> {
    let _operation = OPERATION.lock().await;
    let mut store = storage::load()?;
    let subscription = store
        .subscriptions
        .iter()
        .find(|s| s.id == id)
        .ok_or("vpn_invalid_subscription")?;
    let (_, profiles) = fetch_subscription(&subscription.url).await?;
    replace_subscription_profiles(&mut store, &id, profiles);
    store
        .subscriptions
        .iter_mut()
        .find(|s| s.id == id)
        .ok_or("vpn_invalid_subscription")?
        .updated_at = chrono::Utc::now().to_rfc3339();
    if store.profiles.len() > 512 {
        return Err("vpn_too_many_profiles".into());
    }
    apply(&state, store)
}

#[tauri::command]
pub async fn vpn_remove_subscription(
    state: State<'_, AppState>,
    id: String,
) -> Result<VpnDetails, String> {
    let _operation = OPERATION.lock().await;
    let mut store = storage::load()?;
    store.subscriptions.retain(|s| s.id != id);
    store
        .profiles
        .retain(|p| p.subscription_id.as_ref() != Some(&id));
    if !store
        .profiles
        .iter()
        .any(|p| Some(&p.id) == store.selected_profile.as_ref())
    {
        store.selected_profile = store.profiles.first().map(|p| p.id.clone());
    }
    apply(&state, store)
}

#[tauri::command]
pub async fn vpn_connect(app: AppHandle) -> Result<(), String> {
    let _operation = OPERATION.try_lock().map_err(|_| "vpn_busy")?;
    if !util::lock_mutex(runtime()).cores.is_empty() {
        return Ok(());
    }
    let result = tokio::task::spawn_blocking(move || {
        util::lock_mutex(runtime()).error = None;
        start(&app.state::<AppState>(), &storage::load()?)
    })
    .await
    .map_err(|_| "vpn_start_failed")?;
    if let Err(error) = &result {
        util::lock_mutex(runtime()).error = Some(error.clone());
        logs::error("vpn", error);
    }
    result
}

#[tauri::command]
pub async fn vpn_disconnect() -> Result<(), String> {
    let _operation = OPERATION.try_lock().map_err(|_| "vpn_busy")?;
    tokio::task::spawn_blocking(shutdown)
        .await
        .map_err(|_| "vpn_cleanup_failed")??;
    util::lock_mutex(runtime()).error = None;
    Ok(())
}

#[tauri::command]
pub fn vpn_list_apps() -> Vec<String> {
    let Some(system) = util::process_snapshot() else {
        return Vec::new();
    };
    let mut apps: Vec<_> = system
        .processes()
        .values()
        .filter_map(|p| p.exe())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    apps.sort_by_key(|p| p.to_ascii_lowercase());
    apps.dedup();
    apps
}

#[tauri::command]
pub async fn vpn_test_connection() -> Result<u64, String> {
    let _operation = OPERATION.lock().await;
    let store = util::lock_mutex(runtime())
        .active
        .clone()
        .ok_or("vpn_not_running")?;
    let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{}", store.settings.local_port))
        .map_err(|_| "vpn_test_failed")?;
    let client = reqwest::Client::builder()
        .proxy(proxy)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(7))
        .build()
        .map_err(|_| "vpn_test_failed")?;
    for endpoint in [
        "https://cp.cloudflare.com/generate_204",
        "https://www.gstatic.com/generate_204",
    ] {
        let at = std::time::Instant::now();
        if client
            .get(endpoint)
            .send()
            .await
            .is_ok_and(|response| response.status() == reqwest::StatusCode::NO_CONTENT)
        {
            return Ok(at.elapsed().as_millis() as u64);
        }
    }
    Err("vpn_test_failed".into())
}

#[tauri::command]
pub async fn vpn_pick_app() -> Result<Option<String>, String> {
    #[cfg(not(windows))]
    {
        Err("vpn_windows_only".into())
    }
    #[cfg(windows)]
    {
        tokio::task::spawn_blocking(|| {
            use std::os::windows::ffi::OsStringExt;
            use windows_sys::Win32::UI::Controls::Dialogs::*;
            let mut buffer = vec![0u16; 32768];
            let filter: Vec<u16> = "Windows applications\0*.exe\0\0".encode_utf16().collect();
            let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
            dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
            dialog.lpstrFilter = filter.as_ptr();
            dialog.lpstrFile = buffer.as_mut_ptr();
            dialog.nMaxFile = buffer.len() as u32;
            dialog.Flags =
                OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_DONTADDTORECENT | OFN_NOCHANGEDIR;
            if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
                return if unsafe { CommDlgExtendedError() } == 0 {
                    Ok(None)
                } else {
                    Err("vpn_file_picker_failed".into())
                };
            }
            let length = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
            Ok(Some(
                std::ffi::OsString::from_wide(&buffer[..length])
                    .to_string_lossy()
                    .into_owned(),
            ))
        })
        .await
        .map_err(|_| "vpn_file_picker_failed")?
    }
}

pub fn start_monitor() {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let Ok(_operation) = OPERATION.try_lock() else {
                continue;
            };
            let core_error = {
                let mut runtime = util::lock_mutex(runtime());
                runtime
                    .cores
                    .iter_mut()
                    .find_map(|core| core.ensure_running().err())
            };
            if let Some(error) = core_error {
                let cleanup = shutdown();
                util::lock_mutex(runtime()).error = Some(cleanup.err().unwrap_or(error));
            } else if quick_status().running
                && (crate::warp::quick_status().connected || crate::warp::zapret_running())
            {
                let error = if shutdown().is_ok() {
                    "vpn_external_conflict"
                } else {
                    "vpn_cleanup_failed"
                };
                util::lock_mutex(runtime()).error = Some(error.into());
                logs::warn("vpn", error);
            }
        }
    });
}

pub async fn auto_connect(app: &AppHandle) -> bool {
    let _operation = OPERATION.lock().await;
    if quick_status().running {
        return true;
    }
    let result = (|| {
        let store = storage::load()?;
        if !store.settings.auto_connect {
            return Ok(false);
        }
        start(&app.state::<AppState>(), &store)?;
        Ok(true)
    })();
    result.unwrap_or_else(|error| {
        util::lock_mutex(runtime()).error = Some(error);
        logs::warn("vpn", "VPN autoconnect failed, open VPN settings");
        false
    })
}

pub async fn recover() {
    let _operation = OPERATION.lock().await;
    // Previous versions left this file in the installed zapret service command.
    // Keep it readable until that service is deleted or reinstalled.
    let filter = paths::vpn_dir().join("winws-exclude.txt");
    let legacy = if filter.is_file() {
        util::atomic_write(&filter, b"true")
    } else {
        Ok(())
    };
    if legacy.and_then(|_| cleanup_tunnel_routes(None)).is_err() {
        util::lock_mutex(runtime()).error = Some("vpn_cleanup_failed".into());
        logs::warn("vpn", "Recovery of the previous VPN session failed");
    }
}

#[cfg(test)]
#[test]
fn readiness_requires_a_socks_handshake() {
    for (reply, expected) in [([5, 0], true), ([5, 0xff], false), (*b"HT", false)] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut greeting = [0; 3];
            stream.read_exact(&mut greeting).unwrap();
            assert_eq!(greeting, [5, 1, 0]);
            stream.write_all(&reply).unwrap();
        });
        assert_eq!(proxy_ready(port), expected);
        peer.join().unwrap();
    }
}

#[cfg(all(windows, test))]
#[test]
fn windows_resolves_loopback_alias_and_absent_alias() {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        ConvertInterfaceIndexToLuid, ConvertInterfaceLuidToAlias, GetBestInterface,
    };
    let mut index = 0;
    assert_eq!(
        unsafe { GetBestInterface(u32::from_ne_bytes([127, 0, 0, 1]), &mut index) },
        0
    );
    let mut luid = unsafe { std::mem::zeroed() };
    assert_eq!(unsafe { ConvertInterfaceIndexToLuid(index, &mut luid) }, 0);
    let mut alias = [0u16; 257];
    assert_eq!(
        unsafe { ConvertInterfaceLuidToAlias(&luid, alias.as_mut_ptr(), alias.len()) },
        0
    );
    let length = alias.iter().position(|&c| c == 0).unwrap();
    assert_eq!(
        interface_index(&String::from_utf16(&alias[..length]).unwrap()).unwrap(),
        Some(index)
    );
    assert_eq!(
        interface_index("EasyZapret-Test-Absent-42d2837e").unwrap(),
        None
    );
}
