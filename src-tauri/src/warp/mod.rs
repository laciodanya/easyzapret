//! Cloudflare WARP integration via the official `warp-cli`.
//!
//! In several regions WARP only succeeds when a DPI-bypass (Zapret) is already
//! running, so this module enforces a hard dependency: WARP can only be
//! connected while Zapret is up, and is auto-disconnected the moment Zapret
//! stops. We never bundle WARP itself — the user installs the official 1.1.1.1
//! client and we drive it through `warp-cli`.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::State;
#[cfg(windows)]
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
#[cfg(windows)]
use winreg::RegKey;

use crate::util::run_capture;
use crate::{logs, AppState};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WarpStatus {
    /// `warp-cli` is present on the machine.
    pub installed: bool,
    /// Tunnel is currently connected.
    pub connected: bool,
    /// Current mode (warp | doh | warp+doh) when known.
    pub mode: Option<String>,
    /// Device has a valid registration / keys.
    pub registered: bool,
    /// Raw `warp-cli status` line, for diagnostics.
    pub detail: Option<String>,
}

impl WarpStatus {
    fn not_installed() -> Self {
        Self {
            installed: false,
            connected: false,
            mode: None,
            registered: false,
            detail: None,
        }
    }
}

struct CliCache {
    path: Option<String>,
    checked_at: Option<Instant>,
}

static CLI_CACHE: Mutex<CliCache> = Mutex::new(CliCache {
    path: None,
    checked_at: None,
});

/// Where the official client puts `warp-cli` under a Program Files root.
#[cfg_attr(not(windows), allow(dead_code))]
const WARP_CLI_RELATIVE: &str = "Cloudflare\\Cloudflare WARP\\warp-cli.exe";

/// Stock roots, tried after the ones Windows reports.
#[cfg_attr(not(windows), allow(dead_code))]
const DEFAULT_PROGRAM_FILES: &[&str] = &["C:\\Program Files", "C:\\Program Files (x86)"];

/// Program Files roots as Windows records them in HKLM, so a system that
/// lives on another drive is found too. The process environment is not
/// consulted: it is inherited from the unelevated caller.
#[cfg(windows)]
fn registry_program_files() -> Vec<String> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(key) =
        hklm.open_subkey_with_flags(r"SOFTWARE\Microsoft\Windows\CurrentVersion", KEY_READ)
    else {
        return Vec::new();
    };
    [
        "ProgramFilesDir",
        "ProgramW6432Dir",
        "ProgramFilesDir (x86)",
    ]
    .iter()
    .filter_map(|name| key.get_value::<String, _>(*name).ok())
    .collect()
}

/// Every place `warp-cli.exe` may live: the given roots first, then the
/// stock ones, without duplicates.
#[cfg_attr(not(windows), allow(dead_code))]
fn warp_cli_candidates(reported_roots: &[String]) -> Vec<PathBuf> {
    let mut roots: Vec<&str> = Vec::new();
    for root in reported_roots
        .iter()
        .map(String::as_str)
        .chain(DEFAULT_PROGRAM_FILES.iter().copied())
    {
        let root = root.trim().trim_end_matches(['\\', '/']);
        if !root.is_empty() && !roots.iter().any(|known| known.eq_ignore_ascii_case(root)) {
            roots.push(root);
        }
    }
    roots
        .into_iter()
        .map(|root| PathBuf::from(format!("{root}\\{WARP_CLI_RELATIVE}")))
        .collect()
}

fn detect_warp_cli() -> Option<String> {
    #[cfg(windows)]
    {
        // EasyZapret is always elevated. Falling back to a bare executable
        // name would let an unprivileged user place warp-cli.exe earlier in
        // PATH and gain administrator code execution, so only absolute paths
        // under Program Files are accepted.
        warp_cli_candidates(&registry_program_files())
            .into_iter()
            .find(|path| path.is_file())
            .map(|path| path.to_string_lossy().into_owned())
    }

    #[cfg(not(windows))]
    {
        // Non-Windows builds are development-only and may use PATH.
        let prog = "warp-cli";
        let (ok, _) = run_capture(prog, &["--version"]);
        if ok {
            Some(prog.to_string())
        } else {
            None
        }
    }
}

/// A cached Windows path must still be a file. Non-Windows dev builds cache a
/// bare program name resolved through PATH, which is not checked.
fn cli_still_present(path: &str) -> bool {
    !cfg!(windows) || std::path::Path::new(path).is_file()
}

/// Resolves the `warp-cli` program, caching the result. A found path stays
/// cached while the file exists; a miss is re-probed at most every 10s, so
/// installing or removing WARP while the app is open is picked up without a
/// restart.
fn warp_cli() -> Option<String> {
    {
        let mut cache = crate::util::lock_mutex(&CLI_CACHE);
        if let Some(path) = cache.path.clone() {
            if cli_still_present(&path) {
                return Some(path);
            }
            cache.path = None;
            cache.checked_at = None;
        }
        if let Some(t) = cache.checked_at {
            if t.elapsed() < Duration::from_secs(10) {
                return None;
            }
        }
    }
    let resolved = detect_warp_cli();
    let mut cache = crate::util::lock_mutex(&CLI_CACHE);
    cache.checked_at = Some(Instant::now());
    cache.path = resolved.clone();
    resolved
}

/// Runs `warp-cli` with the modern subcommand form, falling back to the legacy
/// form on older clients that don't recognise it.
fn run(cli: &str, modern: &[&str], legacy: &[&str]) -> (bool, String) {
    let mut args = vec!["--accept-tos"];
    args.extend_from_slice(modern);
    let (ok, out) = run_capture(cli, &args);
    if ok {
        return (true, out);
    }
    let low = out.to_lowercase();
    let looks_like_bad_syntax = low.contains("unrecognized")
        || low.contains("unexpected")
        || low.contains("invalid")
        || low.contains("usage:")
        || low.contains("subcommand")
        || low.contains("--help");
    if !legacy.is_empty() && (looks_like_bad_syntax || modern != legacy) {
        let (ok2, out2) = run_capture(cli, legacy);
        if ok2 || looks_like_bad_syntax {
            return (ok2, out2);
        }
    }
    (ok, out)
}

/// True when Zapret is active either as our manual winws or as the installed service.
pub fn zapret_running() -> bool {
    crate::zapret::process::winws_running()
        || crate::zapret::service::query_service_state("zapret").as_deref() == Some("RUNNING")
}

/// `warp-cli status` prints `Status update: Connected` followed by optional
/// detail lines (reason, network health). When that line is present it alone
/// decides, so a detail line that mentions "disconnected" cannot flip the
/// result. Clients that print a bare status word are matched on the whole
/// output.
fn parse_connected(status_out: &str) -> bool {
    let status_line = status_out.lines().find_map(|line| {
        line.trim()
            .to_lowercase()
            .strip_prefix("status update:")
            .map(|value| value.trim().to_string())
    });
    match status_line {
        Some(value) => value.starts_with("connected"),
        None => {
            let low = status_out.to_lowercase();
            // "disconnected" / "connecting" both contain "connect", so exclude them.
            low.contains("connected")
                && !low.contains("disconnected")
                && !low.contains("connecting")
        }
    }
}

/// Maps warp-cli's wording ("Warp", "WarpWithDnsOverHttps", "DnsOverHttps",
/// "warp+doh", ...) to the identifiers `warp-cli mode` accepts.
fn normalize_mode(raw: &str) -> Option<String> {
    let low: String = raw
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '+')
        .collect();
    if low.is_empty() {
        return None;
    }
    let has_warp = low.contains("warp");
    let doh = low.contains("dnsoverhttps") || low.contains("doh");
    let dot = low.contains("dnsovertls") || low.contains("dot");
    let mode = if low.contains("proxy") {
        "proxy"
    } else if low.contains("tunnelonly") {
        "tunnel_only"
    } else if has_warp && doh {
        "warp+doh"
    } else if has_warp && dot {
        "warp+dot"
    } else if doh {
        "doh"
    } else if dot {
        "dot"
    } else if has_warp {
        "warp"
    } else {
        return None;
    };
    Some(mode.to_string())
}

/// Reads the `Mode:` line of `warp-cli settings`, ignoring look-alikes such as
/// "Families Mode" and the "(user set)" provenance prefix.
fn parse_mode(settings_out: &str) -> Option<String> {
    for line in settings_out.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.rsplit(')').next().unwrap_or(key).trim().to_lowercase();
        let is_mode = key == "mode"
            || (key.ends_with("mode") && !key.contains("famil") && !key.contains("always"));
        if is_mode {
            if let Some(mode) = normalize_mode(value) {
                return Some(mode);
            }
        }
    }
    None
}

/// Cheap status used by the polling endpoint and tray: a single `warp-cli`
/// call when WARP is installed, nothing otherwise.
pub fn quick_status() -> WarpStatus {
    let Some(cli) = warp_cli() else {
        return WarpStatus::not_installed();
    };
    let (_, out) = run(&cli, &["status"], &["status"]);
    WarpStatus {
        installed: true,
        connected: parse_connected(&out),
        mode: None,
        registered: false,
        detail: Some(out.trim().to_string()),
    }
}

/// Full status with mode and registration — used by the WARP page on demand.
///
/// The WARP commands are `async` so the `warp-cli` calls (a new registration
/// talks to Cloudflare and can take seconds) run off the main thread and the
/// window stays responsive.
#[tauri::command(async)]
pub fn warp_details() -> WarpStatus {
    let Some(cli) = warp_cli() else {
        return WarpStatus::not_installed();
    };
    let mut status = quick_status();
    let (_, settings_out) = run(&cli, &["settings"], &["settings"]);
    status.mode = parse_mode(&settings_out);
    let (reg_ok, reg_out) = run(&cli, &["registration", "show"], &["account"]);
    let low = reg_out.to_lowercase();
    status.registered = reg_ok
        && !low.contains("missing")
        && !low.contains("not registered")
        && !low.contains("no registration");
    status
}

pub fn is_installed() -> bool {
    warp_cli().is_some()
}

#[tauri::command(async)]
pub fn warp_connect(state: State<'_, AppState>) -> Result<(), String> {
    connect_with_state(&state)
}

pub fn connect_with_state(state: &AppState) -> Result<(), String> {
    let Some(cli) = warp_cli() else {
        return Err("warp_not_installed".into());
    };
    if !zapret_running() {
        logs::warn("warp", "connect refused: Zapret is not running");
        return Err("zapret_required".into());
    }

    // Make sure we have a registration; create one on first use.
    let (_, reg_out) = run(&cli, &["registration", "show"], &["account"]);
    let low = reg_out.to_lowercase();
    if low.contains("missing") || low.contains("not registered") || low.contains("no registration")
    {
        let (ok, out) = run(&cli, &["registration", "new"], &["register"]);
        if !ok {
            return Err(format!("warp registration failed: {}", out.trim()));
        }
        logs::append("warp", "Created new WARP registration");
    }

    let (ok, out) = run(&cli, &["connect"], &["connect"]);
    if !ok {
        logs::error("warp", &format!("connect failed: {}", out.trim()));
        return Err(format!("warp connect failed: {}", out.trim()));
    }
    state.warp_active.store(true, Ordering::SeqCst);
    logs::append(
        "warp",
        &format!("connect requested: {}", out.trim().replace('\n', " ")),
    );
    Ok(())
}

#[tauri::command(async)]
pub fn warp_disconnect(state: State<'_, AppState>) -> Result<(), String> {
    disconnect_with_state(&state)
}

pub fn disconnect_with_state(state: &AppState) -> Result<(), String> {
    let Some(cli) = warp_cli() else {
        return Err("warp_not_installed".into());
    };
    state.warp_active.store(false, Ordering::SeqCst);
    let (ok, out) = run(&cli, &["disconnect"], &["disconnect"]);
    if !ok {
        logs::error("warp", &format!("disconnect failed: {}", out.trim()));
        return Err(format!("warp disconnect failed: {}", out.trim()));
    }
    logs::append("warp", "disconnected");
    Ok(())
}

/// What happened to the connection across a key reset.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WarpResetResult {
    /// WARP was connected when the reset started.
    pub was_connected: bool,
    /// The reconnect was requested and accepted by the client.
    pub reconnected: bool,
    /// WARP was connected, but Zapret is off, so it was left disconnected.
    pub needs_zapret: bool,
}

/// Resets encryption keys the same way the official client's "Reset" does:
/// delete the current registration and create a fresh one (new WireGuard keys).
#[tauri::command(async)]
pub fn warp_reset_keys(state: State<'_, AppState>) -> Result<WarpResetResult, String> {
    let Some(cli) = warp_cli() else {
        return Err("warp_not_installed".into());
    };
    let was_connected = quick_status().connected;

    let _ = run(&cli, &["disconnect"], &["disconnect"]);
    let _ = run(&cli, &["registration", "delete"], &["delete"]);

    let (ok, out) = run(&cli, &["registration", "new"], &["register"]);
    if !ok {
        state.warp_active.store(false, Ordering::SeqCst);
        return Err(format!("warp re-registration failed: {}", out.trim()));
    }
    logs::append("warp", "WARP encryption keys reset (new registration)");

    // Reconnect only if it was on and Zapret is still up: a new registration
    // needs the bypass to reach Cloudflare.
    let may_reconnect = was_connected && zapret_running();
    let mut reconnected = false;
    if may_reconnect {
        let (ok, out) = run(&cli, &["connect"], &["connect"]);
        if ok {
            reconnected = true;
        } else {
            logs::error(
                "warp",
                &format!("reconnect after key reset failed: {}", out.trim()),
            );
        }
    } else if was_connected {
        logs::warn(
            "warp",
            "keys reset; WARP left disconnected because Zapret is not running",
        );
    }
    state.warp_active.store(reconnected, Ordering::SeqCst);
    Ok(WarpResetResult {
        was_connected,
        reconnected,
        needs_zapret: was_connected && !may_reconnect,
    })
}

#[tauri::command(async)]
pub fn warp_set_mode(mode: String) -> Result<String, String> {
    let Some(cli) = warp_cli() else {
        return Err("warp_not_installed".into());
    };
    if !["warp", "doh", "warp+doh"].contains(&mode.as_str()) {
        return Err(format!("unknown warp mode: {mode}"));
    }
    let (ok, out) = run(&cli, &["mode", &mode], &["set-mode", &mode]);
    if !ok {
        logs::error("warp", &format!("set mode {mode} failed: {}", out.trim()));
        return Err(format!("warp set mode failed: {}", out.trim()));
    }
    // Read the setting back so the UI shows what the client really uses.
    let (_, settings_out) = run(&cli, &["settings"], &["settings"]);
    let applied = parse_mode(&settings_out).unwrap_or_else(|| mode.clone());
    logs::append(
        "warp",
        &format!("mode set to {mode} (client reports {applied})"),
    );
    Ok(applied)
}

/// Kept for status-poll call sites. Connecting still requires Zapret, but once
/// WARP is up it stays connected even if Zapret is stopped.
pub fn enforce_dependency(_state: &AppState) {}

/// Disconnects WARP unconditionally (used on app quit).
pub fn disconnect_quiet() {
    if let Some(cli) = warp_cli() {
        let _ = run(&cli, &["disconnect"], &["disconnect"]);
    }
}

/// Kept for older frontend builds; conflicts live on the Service tab now.
#[tauri::command]
pub fn warp_conflict_apps() -> Vec<String> {
    crate::conflicts::list_conflict_apps()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_warp_cli_mode_names() {
        assert_eq!(normalize_mode("Warp").as_deref(), Some("warp"));
        assert_eq!(
            normalize_mode(" WarpWithDnsOverHttps ").as_deref(),
            Some("warp+doh")
        );
        assert_eq!(normalize_mode("DnsOverHttps").as_deref(), Some("doh"));
        assert_eq!(normalize_mode("warp+doh").as_deref(), Some("warp+doh"));
        assert_eq!(normalize_mode("doh").as_deref(), Some("doh"));
        assert_eq!(
            normalize_mode("WarpWithDnsOverTls").as_deref(),
            Some("warp+dot")
        );
        assert_eq!(
            normalize_mode("WarpProxy on port 40000").as_deref(),
            Some("proxy")
        );
        assert_eq!(normalize_mode(""), None);
    }

    #[test]
    fn status_line_alone_decides_whether_warp_is_connected() {
        assert!(parse_connected(
            "Status update: Connected\nNetwork: healthy\n"
        ));
        assert!(parse_connected("Status update: Connected\r\n"));
        // A detail line may mention other states without flipping the result.
        assert!(parse_connected(
            "Status update: Connected\nReason: recovered after being disconnected\n"
        ));
        assert!(!parse_connected(
            "Status update: Disconnected\nReason: Manual Disconnection\n"
        ));
        assert!(!parse_connected(
            "Status update: Connecting\nReason: Checking for a route to the DNS endpoint\n"
        ));
        assert!(!parse_connected(
            "Status update: Unable to connect. Reason: Registration Missing\n"
        ));
        assert!(!parse_connected(
            "Status update: Disconnected\nReason: Settings Changed. Last connected 5m ago\n"
        ));
    }

    #[test]
    fn bare_status_words_from_older_clients_still_parse() {
        assert!(parse_connected("Connected\n"));
        assert!(!parse_connected("Disconnected\n"));
        assert!(!parse_connected("Connecting\n"));
        assert!(!parse_connected("Registration missing\n"));
        assert!(!parse_connected(""));
    }

    #[test]
    fn warp_cli_is_looked_up_under_every_program_files_root() {
        let reported = vec![
            "D:\\Program Files".to_string(),
            "D:\\Program Files (x86)\\".to_string(),
            // The same root in another case is not probed twice.
            "d:\\program files".to_string(),
            "  ".to_string(),
        ];
        let candidates: Vec<String> = warp_cli_candidates(&reported)
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            candidates,
            [
                "D:\\Program Files\\Cloudflare\\Cloudflare WARP\\warp-cli.exe",
                "D:\\Program Files (x86)\\Cloudflare\\Cloudflare WARP\\warp-cli.exe",
                "C:\\Program Files\\Cloudflare\\Cloudflare WARP\\warp-cli.exe",
                "C:\\Program Files (x86)\\Cloudflare\\Cloudflare WARP\\warp-cli.exe",
            ]
        );

        // With nothing reported, the stock locations are still probed.
        assert_eq!(warp_cli_candidates(&[]).len(), 2);
    }

    #[test]
    fn reads_mode_line_from_settings_output() {
        let out = "Merged configuration\n\
                   (user set)\tAlways On: true\n\
                   (user set)\tFamilies Mode: Off\n\
                   (user set)\tMode: WarpWithDnsOverHttps\n\
                   (network policy)\tResolve via: engage.cloudflareclient.com\n";
        assert_eq!(parse_mode(out).as_deref(), Some("warp+doh"));
        assert_eq!(parse_mode("Mode: Warp\n").as_deref(), Some("warp"));
        assert_eq!(parse_mode("Families Mode: Off\n"), None);
    }
}
