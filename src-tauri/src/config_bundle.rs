//! Shareable EasyZapret config: app settings, user lists and Service tab state.
//!
//! Share as a short pasteable key (`EZ-…`, ≤ 25 chars via pastes.dev) or as JSON.
//! Component install versions and machine-local autopilot network memory are
//! not included.

use serde::{Deserialize, Serialize};

use crate::settings::{self, Settings};
use crate::util;
use crate::zapret::{self, strategy};

const FORMAT: &str = "easyzapret-config";
const FORMAT_VERSION: u32 = 2;
/// Short share codes: `EZ-` + pastes.dev key (always ≤ 25 chars).
const KEY_PREFIX: &str = "EZ-";
const KEY_MAX_LEN: usize = 25;
const PASTES_BASE: &str = "https://api.pastes.dev";
const PASTES_UA: &str = "EasyZapret (github.com/laciodanya/easyzapret)";

/// Settings keys that never travel in a shared config: stripped on export and
/// ignored on import. `zapret2TourSeen` and `easyzapretExportVersion` only
/// occur in configs exported by older versions.
const LOCAL_ONLY_FIELDS: &[&str] = &[
    "zapretVersion",
    "zapret2Version",
    "tgVersion",
    "engine",
    "zapret2MigrationDone",
    "migratedFromZapret1",
    "onboardingV2Seen",
    "lastSeenChangelogVersion",
    "zapret2TourSeen",
    "easyzapretExportVersion",
];

const LIST_FILES: &[&str] = &[
    "list-general-user.txt",
    "list-exclude-user.txt",
    "ipset-exclude-user.txt",
    "ipset-all.txt",
    "ipset-all.txt.backup",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ServiceBundle {
    game_filter_mode: String,
    /// none | loaded | any — also encoded in list files; kept for clarity.
    ipset_mode: String,
    auto_update_check: bool,
    /// Basename without `.bin`, if an ACTIVE_* slot matches a known fake.
    #[serde(default)]
    active_fake_discord: Option<String>,
    #[serde(default)]
    active_fake_game: Option<String>,
    /// YouTube WS mode, when the exporting engine has that setting.
    #[serde(default)]
    youtube_ws_mode: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigBundle {
    format: String,
    format_version: u32,
    #[serde(default)]
    exported_at: Option<String>,
    #[serde(default)]
    exported_by_version: Option<String>,
    settings: serde_json::Value,
    #[serde(default)]
    service: Option<ServiceBundle>,
    /// Map of list file name → full text content.
    #[serde(default)]
    lists: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigImportResult {
    pub settings: Settings,
    pub lists_written: usize,
    pub service_applied: bool,
    pub warnings: Vec<String>,
}

fn read_list_file(name: &str) -> Option<String> {
    let path = zapret::engine::active().lists_dir().join(name);
    std::fs::read_to_string(path).ok()
}

fn write_list_file(name: &str, content: &str) -> Result<(), String> {
    if !LIST_FILES.contains(&name) {
        return Err(format!("list file is not allowed in config: {name}"));
    }
    let dir = zapret::engine::active().lists_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    util::atomic_write(&dir.join(name), content.as_bytes())
}

fn collect_service() -> ServiceBundle {
    let service = zapret::service::get_service_settings();
    let fakes = zapret::service::get_active_fakes().ok();
    ServiceBundle {
        game_filter_mode: service.game_filter_mode,
        ipset_mode: service.ipset_mode,
        auto_update_check: service.auto_update_check,
        active_fake_discord: fakes.as_ref().and_then(|f| f.discord_current.clone()),
        active_fake_game: fakes.as_ref().and_then(|f| f.game_current.clone()),
        youtube_ws_mode: service
            .youtube_ws_supported
            .then_some(service.youtube_ws_mode),
    }
}

fn settings_for_export(settings: &Settings) -> Result<serde_json::Value, String> {
    let mut value = serde_json::to_value(settings).map_err(|e| e.to_string())?;
    if let Some(object) = value.as_object_mut() {
        // Component versions, the active engine and migration/tour progress
        // describe this install, not the shared preferences.
        for local in LOCAL_ONLY_FIELDS {
            object.remove(*local);
        }
    }
    Ok(value)
}

fn merge_settings_json(
    current: &Settings,
    incoming: serde_json::Value,
) -> Result<Settings, String> {
    let mut patch = match incoming {
        serde_json::Value::Object(map) => map,
        _ => return Err("config settings must be an object".into()),
    };
    for local in LOCAL_ONLY_FIELDS {
        patch.remove(*local);
    }

    let mut merged = serde_json::to_value(current).map_err(|e| e.to_string())?;
    if let serde_json::Value::Object(target) = &mut merged {
        for (key, value) in patch {
            let nested = (key == "autopilot" || key == "autostart")
                && matches!(value, serde_json::Value::Object(_))
                && matches!(target.get(&key), Some(serde_json::Value::Object(_)));
            if nested {
                if let (Some(serde_json::Value::Object(dst)), serde_json::Value::Object(src)) =
                    (target.get_mut(&key), value)
                {
                    for (nested_key, nested_value) in src {
                        dst.insert(nested_key, nested_value);
                    }
                }
            } else {
                target.insert(key, value);
            }
        }
    }

    let mut next: Settings =
        serde_json::from_value(merged).map_err(|e| format!("invalid settings in config: {e}"))?;
    if next.theme == "purple" {
        next.theme = "dark".into();
    }
    if next.autostart.auto_start_warp {
        next.autostart.auto_start_zapret = true;
    }
    next.zapret_version = current.zapret_version.clone();
    next.tg_version = current.tg_version.clone();
    next.last_seen_changelog_version = current.last_seen_changelog_version.clone();
    Ok(next)
}

fn apply_settings_value(incoming: serde_json::Value) -> Result<Settings, String> {
    let current = settings::load();
    let next = merge_settings_json(&current, incoming)?;
    settings::update(|settings| *settings = next.clone())
}

fn apply_service(service: &ServiceBundle, warnings: &mut Vec<String>) -> bool {
    let mut ok = true;
    if let Err(e) = strategy::set_game_filter_mode(&service.game_filter_mode) {
        warnings.push(format!("game filter: {e}"));
        ok = false;
    }
    if let Err(e) = zapret::service::set_auto_update_check(service.auto_update_check) {
        warnings.push(format!("auto update check: {e}"));
        ok = false;
    }
    // List files already encode ipset mode; still try the explicit setter when
    // files were not provided, so a service-only fragment still works.
    if let Err(e) = zapret::service::set_ipset_mode(service.ipset_mode.clone()) {
        // "no_backup" is expected when lists already wrote the loaded file.
        if e != "no_backup" {
            warnings.push(format!("ipset mode: {e}"));
        }
    }
    // Only an engine that has the setting can take it; elsewhere it is skipped.
    if let Some(mode) = service.youtube_ws_mode.as_deref() {
        if strategy::youtube_ws_supported(zapret::engine::active()) {
            if let Err(e) = strategy::set_youtube_ws_mode(mode) {
                warnings.push(format!("YouTube WS: {e}"));
            }
        }
    }
    if let Some(name) = service.active_fake_discord.as_deref() {
        if let Err(e) = zapret::service::set_active_fake("discord".into(), name.into()) {
            warnings.push(format!("discord fake '{name}': {e}"));
        }
    }
    if let Some(name) = service.active_fake_game.as_deref() {
        if let Err(e) = zapret::service::set_active_fake("game".into(), name.into()) {
            warnings.push(format!("game fake '{name}': {e}"));
        }
    }
    ok
}

fn build_bundle(app: &tauri::AppHandle) -> Result<ConfigBundle, String> {
    let settings = settings::load();
    let mut lists = std::collections::BTreeMap::new();
    for name in LIST_FILES {
        if let Some(content) = read_list_file(name) {
            lists.insert((*name).to_string(), content);
        }
    }

    Ok(ConfigBundle {
        format: FORMAT.into(),
        format_version: FORMAT_VERSION,
        exported_at: Some(chrono::Utc::now().to_rfc3339()),
        exported_by_version: Some(app.package_info().version.to_string()),
        settings: settings_for_export(&settings)?,
        service: Some(collect_service()),
        lists,
    })
}

/// Builds a portable JSON config that can be shared between installs.
#[tauri::command]
pub fn export_settings(app: tauri::AppHandle) -> Result<String, String> {
    let bundle = build_bundle(&app)?;
    serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())
}

fn normalize_share_key(raw: &str) -> Result<String, String> {
    // pastes.dev keys are case-sensitive — only normalize the EZ- prefix.
    let trimmed = raw.trim().replace([' ', '\n', '\r', '\t'], "");
    let key = if let Some(rest) = trimmed
        .strip_prefix("EZ-")
        .or_else(|| trimmed.strip_prefix("ez-"))
    {
        format!("EZ-{rest}")
    } else if let Some(rest) = trimmed
        .strip_prefix("EZ")
        .or_else(|| trimmed.strip_prefix("ez"))
    {
        if rest.starts_with('1') && rest.get(1..2) == Some(".") {
            return Err(
                "legacy EZ1.… keys are no longer supported — create a new short key".into(),
            );
        }
        format!("EZ-{rest}")
    } else {
        return Err(format!(
            "share key must look like EZ-… and be at most {KEY_MAX_LEN} characters"
        ));
    };
    if key.len() > KEY_MAX_LEN {
        return Err(format!(
            "share key must look like EZ-… and be at most {KEY_MAX_LEN} characters"
        ));
    }
    let body = &key[KEY_PREFIX.len()..];
    if body.is_empty()
        || !body
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("invalid share key".into());
    }
    Ok(key)
}

/// Uploads the config to pastes.dev and returns a short `EZ-…` code (≤ 25 chars).
#[tauri::command]
pub async fn export_settings_key(app: tauri::AppHandle) -> Result<String, String> {
    let json = export_settings(app)?;
    let client = reqwest::Client::builder()
        .user_agent(PASTES_UA)
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .post(format!("{PASTES_BASE}/post"))
        .header("Content-Type", "text/json")
        .body(json)
        .send()
        .await
        .map_err(|e| format!("failed to upload config key: {e}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "failed to upload config key (HTTP {})",
            response.status()
        ));
    }
    // Prefer Location header; fall back to JSON {"key":"…"}.
    let from_location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(|loc| {
            loc.trim()
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(loc)
                .to_string()
        })
        .filter(|k| !k.is_empty());
    let paste_key = if let Some(key) = from_location {
        key
    } else {
        let pasted: serde_json::Value = response
            .json()
            .await
            .map_err(|e| format!("invalid paste response: {e}"))?;
        pasted
            .get("key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "paste service returned no key".to_string())?
            .to_string()
    };
    let code = format!("{KEY_PREFIX}{paste_key}");
    if code.len() > KEY_MAX_LEN {
        return Err(format!("paste key too long ({}); try again", code.len()));
    }
    Ok(code)
}

async fn fetch_share_key(key: &str) -> Result<String, String> {
    let normalized = normalize_share_key(key)?;
    let paste_id = &normalized[KEY_PREFIX.len()..];
    let client = reqwest::Client::builder()
        .user_agent(PASTES_UA)
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(format!("{PASTES_BASE}/{paste_id}"))
        .send()
        .await
        .map_err(|e| format!("failed to download config key: {e}"))?;
    if response.status().as_u16() == 404 {
        return Err("share key not found or expired".into());
    }
    if !response.status().is_success() {
        return Err(format!(
            "failed to download config key (HTTP {})",
            response.status()
        ));
    }
    response
        .text()
        .await
        .map_err(|e| format!("failed to read config key payload: {e}"))
}

fn parse_bundle_json(json: &str) -> Result<ConfigBundle, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("invalid config JSON: {e}"))?;

    // Legacy v1: flat settings object with easyzapretExportVersion.
    if value
        .get("format")
        .and_then(|v| v.as_str())
        .is_none_or(|f| f != FORMAT)
    {
        if value.get("easyzapretExportVersion").is_some() || value.get("autopilot").is_some() {
            return Ok(ConfigBundle {
                format: FORMAT.into(),
                format_version: 1,
                exported_at: None,
                exported_by_version: None,
                settings: value,
                service: None,
                lists: std::collections::BTreeMap::new(),
            });
        }
        return Err("not an EasyZapret config file".into());
    }

    serde_json::from_value(value).map_err(|e| format!("invalid EasyZapret config: {e}"))
}

/// Imports a previously exported JSON config or a short `EZ-…` share key.
#[tauri::command]
pub async fn import_settings(json: String) -> Result<ConfigImportResult, String> {
    let trimmed = json.trim();
    let payload = if !trimmed.contains('{')
        && (trimmed.starts_with("EZ-")
            || trimmed.starts_with("ez-")
            || trimmed.starts_with("EZ")
            || trimmed.starts_with("ez"))
        && trimmed.len() <= KEY_MAX_LEN
    {
        fetch_share_key(trimmed).await?
    } else {
        trimmed.to_string()
    };

    let bundle = parse_bundle_json(&payload)?;
    if bundle.format_version > FORMAT_VERSION {
        return Err(format!(
            "config format version {} is newer than this app supports ({FORMAT_VERSION})",
            bundle.format_version
        ));
    }

    let mut warnings = Vec::new();
    let settings = apply_settings_value(bundle.settings)?;

    let mut lists_written = 0usize;
    for (name, content) in &bundle.lists {
        match write_list_file(name, content) {
            Ok(()) => lists_written += 1,
            Err(e) => warnings.push(e),
        }
    }

    let service_applied = if let Some(service) = bundle.service.as_ref() {
        // When list files were written, ipset mode is already correct; still
        // apply game filter / auto-update / fakes and best-effort ipset mode.
        apply_service(service, &mut warnings)
    } else {
        false
    };

    crate::logs::append(
        "app",
        &format!(
            "config imported (lists={lists_written}, service={}, warnings={})",
            service_applied,
            warnings.len()
        ),
    );

    Ok(ConfigImportResult {
        settings,
        lists_written,
        service_applied,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_legacy_flat_export() {
        let raw = json!({
            "easyzapretExportVersion": 1,
            "theme": "dark",
            "autopilot": { "enabled": true }
        })
        .to_string();
        let bundle = parse_bundle_json(&raw).unwrap();
        assert_eq!(bundle.format_version, 1);
        assert!(bundle.service.is_none());
        assert_eq!(bundle.settings["theme"], "dark");
    }

    #[test]
    fn imported_config_cannot_change_the_engine_or_onboarding_state() {
        let current = Settings {
            engine: zapret::engine::Engine::Zapret2,
            zapret2_migration_done: true,
            migrated_from_zapret1: true,
            onboarding_v2_seen: true,
            zapret2_version: Some("2.0.0".into()),
            ..Settings::default()
        };
        // A config shared by someone who is on the legacy engine and has not
        // seen the tour.
        let incoming = json!({
            "theme": "dark",
            "engine": "zapret1",
            "zapret2MigrationDone": false,
            "migratedFromZapret1": false,
            "onboardingV2Seen": false,
            "zapret2Version": null,
            "selectedStrategyZapret2": "general (ALT).bat"
        });

        let merged = merge_settings_json(&current, incoming).unwrap();

        assert_eq!(merged.theme, "dark");
        assert_eq!(
            merged.selected_strategy_zapret2.as_deref(),
            Some("general (ALT).bat")
        );
        assert_eq!(merged.engine, zapret::engine::Engine::Zapret2);
        assert!(merged.zapret2_migration_done);
        assert!(merged.migrated_from_zapret1);
        assert!(merged.onboarding_v2_seen);
        assert_eq!(merged.zapret2_version.as_deref(), Some("2.0.0"));

        // And an export does not carry them out either.
        let exported = settings_for_export(&current).unwrap();
        for local in LOCAL_ONLY_FIELDS {
            assert!(exported.get(*local).is_none(), "{local} was exported");
        }
    }

    #[test]
    fn parses_v2_bundle() {
        let raw = json!({
            "format": "easyzapret-config",
            "formatVersion": 2,
            "settings": { "theme": "light" },
            "service": {
                "gameFilterMode": "all",
                "ipsetMode": "loaded",
                "autoUpdateCheck": true
            },
            "lists": {
                "list-general-user.txt": "example.com\n"
            }
        })
        .to_string();
        let bundle = parse_bundle_json(&raw).unwrap();
        assert_eq!(bundle.format_version, 2);
        assert_eq!(bundle.lists["list-general-user.txt"], "example.com\n");
        assert_eq!(bundle.service.unwrap().game_filter_mode, "all");
    }

    #[test]
    fn rejects_unknown_format() {
        let err = parse_bundle_json(r#"{"format":"other","formatVersion":1}"#).unwrap_err();
        assert!(err.contains("not an EasyZapret config") || err.contains("invalid"));
    }

    #[test]
    fn normalizes_short_share_keys() {
        assert_eq!(
            normalize_share_key("ez-Ab12Cd34Ef").unwrap(),
            "EZ-Ab12Cd34Ef"
        );
        assert!(normalize_share_key("EZ-").is_err());
        assert!(normalize_share_key(&format!("EZ-{}", "a".repeat(30))).is_err());
    }

    #[test]
    fn parse_bundle_still_works() {
        let raw = json!({
            "format": "easyzapret-config",
            "formatVersion": 2,
            "settings": { "theme": "dark" },
            "lists": {}
        })
        .to_string();
        let bundle = parse_bundle_json(&raw).unwrap();
        assert_eq!(bundle.settings["theme"], "dark");
    }
}
