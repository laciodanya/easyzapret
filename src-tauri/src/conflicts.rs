//! Third-party bypass / gaming-VPN tools that often break Zapret (and WARP).

use crate::util;

/// Process-name / path substrings → display label.
const CONFLICT_MARKERS: &[(&str, &str)] = &[
    ("exitlag", "ExitLag"),
    ("gearup", "GearUP"),
    ("gear up", "GearUP"),
    ("wtfast", "WTFast"),
    ("mudfish", "Mudfish"),
    ("goodbyedpi", "GoodbyeDPI"),
    ("zapretgui", "ZapretGUI"),
];

fn match_label(haystack: &str) -> Option<&'static str> {
    for (marker, label) in CONFLICT_MARKERS {
        if haystack.contains(marker) {
            return Some(*label);
        }
    }
    None
}

/// Detects running ExitLag / GearUP / similar tools.
#[tauri::command]
pub fn list_conflict_apps() -> Vec<String> {
    let Some(sys) = util::process_snapshot() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for process in sys.processes().values() {
        let name = process.name().to_string_lossy().to_ascii_lowercase();
        let exe = process
            .exe()
            .map(|p| p.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let haystack = format!("{name} {exe}");
        if let Some(label) = match_label(&haystack) {
            if !found.iter().any(|x| x == label) {
                found.push(label.to_string());
            }
        }
    }
    found.sort();
    found
}

/// Force-closes processes that match the conflict markers.
/// Returns the display labels that were targeted.
#[tauri::command]
pub fn kill_conflict_apps() -> Result<Vec<String>, String> {
    let Some(sys) = util::process_snapshot() else {
        return Err("cannot enumerate processes".into());
    };

    let mut killed_labels = Vec::new();
    for process in sys.processes().values() {
        let name = process.name().to_string_lossy().to_ascii_lowercase();
        // Never touch our own stack.
        if name.eq_ignore_ascii_case("winws.exe")
            || name.eq_ignore_ascii_case("winws2.exe")
            || name.eq_ignore_ascii_case("easyzapret.exe")
        {
            continue;
        }
        let exe = process
            .exe()
            .map(|p| p.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let haystack = format!("{name} {exe}");
        let Some(label) = match_label(&haystack) else {
            continue;
        };

        #[cfg(windows)]
        {
            let pid = process.pid().as_u32().to_string();
            let _ = util::run_capture("taskkill", &["/PID", &pid, "/T", "/F"]);
        }
        #[cfg(not(windows))]
        {
            process.kill();
        }

        if !killed_labels.iter().any(|x| x == label) {
            killed_labels.push(label.to_string());
        }
    }

    killed_labels.sort();
    crate::logs::append(
        "app",
        &format!("Closed conflicting apps: {killed_labels:?}"),
    );
    Ok(killed_labels)
}
