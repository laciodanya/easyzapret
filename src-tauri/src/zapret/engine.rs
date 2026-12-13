//! Active zapret engine. zapret2 (winws2 + Lua) is the main engine; zapret1
//! (winws, pinned to 1.10.4) stays on disk as the legacy fallback.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::{logs, paths, settings, util, AppState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Engine {
    Zapret1,
    #[default]
    Zapret2,
}

impl Engine {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Zapret1 => "zapret1",
            Self::Zapret2 => "zapret2",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "zapret1" | "v1" | "1" => Some(Self::Zapret1),
            "zapret2" | "v2" | "2" => Some(Self::Zapret2),
            _ => None,
        }
    }

    pub fn exe_name(self) -> &'static str {
        match self {
            Self::Zapret1 => "winws.exe",
            Self::Zapret2 => "winws2.exe",
        }
    }

    pub fn root_dir(self) -> std::path::PathBuf {
        match self {
            Self::Zapret1 => paths::zapret_dir(),
            Self::Zapret2 => paths::zapret2_dir(),
        }
    }

    pub fn bin_dir(self) -> std::path::PathBuf {
        self.root_dir().join("bin")
    }

    pub fn lists_dir(self) -> std::path::PathBuf {
        self.root_dir().join("lists")
    }

    pub fn utils_dir(self) -> std::path::PathBuf {
        self.root_dir().join("utils")
    }

    pub fn lua_dir(self) -> std::path::PathBuf {
        self.root_dir().join("lua")
    }

    pub fn exe_path(self) -> std::path::PathBuf {
        self.bin_dir().join(self.exe_name())
    }

    pub fn is_installed(self) -> bool {
        match self {
            Self::Zapret1 => self.exe_path().is_file(),
            Self::Zapret2 => self.exe_path().is_file() && self.lua_dir().is_dir(),
        }
    }
}

pub fn active() -> Engine {
    settings::load().engine
}

pub fn selected_strategy(engine: Engine) -> Option<String> {
    let s = settings::load();
    match engine {
        Engine::Zapret1 => s.selected_strategy,
        Engine::Zapret2 => s.selected_strategy_zapret2,
    }
}

/// The strategy to start `engine` with: its selection when that file exists,
/// otherwise general.bat or the first strategy of the tree. A release can
/// drop a strategy the user had selected (2.0.0 dropped "YouTube WS").
pub fn startable_strategy(engine: Engine) -> Option<String> {
    let available = super::strategy::list_strategies_for(engine).unwrap_or_default();
    pick_strategy(selected_strategy(engine).as_deref(), None, &available)
}

pub fn set_selected_strategy(engine: Engine, bat: Option<String>) -> Result<(), String> {
    settings::update(|s| match engine {
        Engine::Zapret1 => s.selected_strategy = bat,
        Engine::Zapret2 => s.selected_strategy_zapret2 = bat,
    })
    .map(|_| ())
}

/// Result returned to the UI after a successful engine switch.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineSwitchResult {
    pub engine: Engine,
    pub installed: bool,
    pub service_reinstalled: bool,
    /// A strategy that ran as a plain process before the switch is running
    /// again on the new engine.
    pub restarted: bool,
    /// Why that restart did not happen. The switch itself still succeeded.
    pub restart_error: Option<String>,
    pub settings: settings::Settings,
}

/// Stops our service and both of our engine exes. Returns an error with the
/// surviving PID when the old instance is still alive. Does not kill a
/// winws that belongs to another install.
pub fn teardown_both_engines(state: &AppState) -> Result<(), String> {
    super::service::release_for_engine_switch(state)
}

fn reject_while_busy(state: &AppState) -> Result<(), String> {
    if state.tests_running.load(Ordering::SeqCst) {
        return Err("zapret_tests_running".into());
    }
    if state.files_busy.load(Ordering::SeqCst) {
        return Err("files_busy".into());
    }
    Ok(())
}

/// What was running before the switch, captured while it is still running.
struct PreviousRun {
    engine: Engine,
    /// `Some(running)` when our zapret service is registered.
    service: Option<bool>,
    service_strategy: Option<String>,
    /// Strategy the previous engine was using: the service's, else the
    /// selected one. Its namesake is the first choice on the new engine.
    strategy: Option<String>,
    /// A strategy started as a plain process, without the service.
    manual: bool,
}

/// Makes `target` the active engine: stops whatever is running, repoints the
/// zapret service and starts the bypass again if it was on.
///
/// A missing tree is downloaded first, while the previous engine still runs,
/// so a failed download leaves the user exactly where they were.
pub async fn switch_engine(app: &AppHandle, target: Engine) -> Result<EngineSwitchResult, String> {
    let state = app.state::<AppState>();

    reject_while_busy(&state)?;
    if state.autopilot_busy.load(Ordering::SeqCst) {
        return Err("autopilot_busy".into());
    }

    let previous_engine = active();
    // Decide before teardown. A foreign zapret service is left alone, and a
    // failure here does not stop the engine that is still running.
    let service = super::service::prepare_managed_service_switch()?;
    let service_strategy = if service.is_some() {
        super::service::service_strategy()
            .map(|name| format!("{name}.bat"))
            .or_else(|| selected_strategy(previous_engine))
    } else {
        None
    };
    let previous = PreviousRun {
        engine: previous_engine,
        service,
        strategy: service_strategy
            .clone()
            .or_else(|| selected_strategy(previous_engine)),
        service_strategy,
        manual: service.is_none() && !super::process::our_processes(previous_engine).is_empty(),
    };

    if !target.is_installed() {
        match target {
            Engine::Zapret1 => crate::updates::install_zapret1(app.clone()).await?,
            Engine::Zapret2 => crate::updates::install_zapret2(app.clone()).await?,
        };
    }
    if !target.is_installed() {
        return Err(match target {
            Engine::Zapret1 => "zapret1_not_installed".into(),
            Engine::Zapret2 => "zapret2_not_installed".into(),
        });
    }

    // Everything below is synchronous: the lifecycle lock is not held across
    // an await.
    apply_engine_switch(&state, target, &previous)
}

/// Strategy for the engine being switched to, out of the bats in its tree:
/// its own selection if that file is still there, else the namesake of what
/// the previous engine used (FlowSeal keeps the same names in both builds),
/// else general.bat, else the first one.
fn pick_strategy(
    own: Option<&str>,
    previous: Option<&str>,
    available: &[String],
) -> Option<String> {
    let on_disk = |name: &str| {
        available
            .iter()
            .find(|bat| bat.eq_ignore_ascii_case(name))
            .cloned()
    };
    own.and_then(on_disk)
        .or_else(|| previous.and_then(on_disk))
        .or_else(|| on_disk("general.bat"))
        .or_else(|| available.first().cloned())
}

fn apply_engine_switch(
    state: &AppState,
    target: Engine,
    previous: &PreviousRun,
) -> Result<EngineSwitchResult, String> {
    let _lifecycle = super::process::lock_lifecycle();
    reject_while_busy(state)?;
    teardown_both_engines(state)?;

    let available = super::strategy::list_strategies_for(target).unwrap_or_default();
    let target_bat = pick_strategy(
        selected_strategy(target).as_deref(),
        previous.strategy.as_deref(),
        &available,
    );

    if let Some(was_running) = previous.service {
        let Some(bat) = target_bat.as_deref() else {
            restore_previous_service(previous, was_running);
            return Err("no strategy file to configure the zapret service".into());
        };
        if let Err(e) = super::service::configure_zapret_service_for(target, bat, false) {
            restore_previous_service(previous, was_running);
            return Err(format!("failed to update the zapret service: {e}"));
        }
        if was_running {
            match super::service::start_installed_service_for(target) {
                Ok(pid) => super::process::remember_service_launch(state, target, bat, pid),
                Err(e) => {
                    restore_previous_service(previous, true);
                    return Err(format!(
                        "failed to start the zapret service after the engine switch: {e}"
                    ));
                }
            }
        }
    }

    let next_settings = match settings::update(|s| {
        s.engine = target;
        // Reaching zapret2 by any road completes the one-time migration.
        if target == Engine::Zapret2 && !s.zapret2_migration_done {
            s.zapret2_migration_done = true;
            s.migrated_from_zapret1 = true;
        }
        // Unchanged when the engine's own selection is still on disk;
        // otherwise this records the strategy that was picked for it above.
        if let Some(bat) = &target_bat {
            match target {
                Engine::Zapret1 => s.selected_strategy = Some(bat.clone()),
                Engine::Zapret2 => s.selected_strategy_zapret2 = Some(bat.clone()),
            }
        }
    }) {
        Ok(settings) => settings,
        Err(e) => {
            if let Some(was_running) = previous.service {
                restore_previous_service(previous, was_running);
            }
            return Err(e);
        }
    };

    // The engine is switched from here on. A strategy that ran as a plain
    // process comes back on the new engine; if it does not start, the user
    // still ends up on `target` and sees why the bypass is off.
    let mut restarted = false;
    let mut restart_error = None;
    if previous.manual {
        match target_bat.as_deref() {
            Some(bat) => match super::process::start_strategy_locked(state, target, bat) {
                Ok(()) => restarted = true,
                Err(e) => restart_error = Some(e),
            },
            None => restart_error = Some("no strategy file to start".to_string()),
        }
        if let Some(error) = &restart_error {
            logs::warn(
                "zapret",
                &format!(
                    "engine switched to {}, but the strategy did not start again: {error}",
                    target.as_str()
                ),
            );
        }
    }

    let service_reinstalled = previous.service.is_some();
    logs::append(
        "zapret",
        &format!(
            "Engine switched {} → {} (service_reinstalled={service_reinstalled}, restarted={restarted})",
            previous.engine.as_str(),
            target.as_str()
        ),
    );

    Ok(EngineSwitchResult {
        engine: target,
        installed: true,
        service_reinstalled,
        restarted,
        restart_error,
        settings: next_settings,
    })
}

fn restore_previous_service(previous: &PreviousRun, was_running: bool) {
    let Some(strategy) = previous
        .service_strategy
        .as_deref()
        .filter(|name| previous.engine.root_dir().join(name).is_file())
    else {
        logs::error(
            "zapret",
            "could not restore the previous zapret service: strategy file is missing",
        );
        return;
    };
    if let Err(e) =
        super::service::configure_zapret_service_for(previous.engine, strategy, was_running)
    {
        logs::error(
            "zapret",
            &format!("failed to restore the previous zapret service: {e}"),
        );
    }
}

#[tauri::command]
pub async fn set_zapret_engine(
    app: AppHandle,
    engine: String,
) -> Result<EngineSwitchResult, String> {
    let target = Engine::parse(&engine).ok_or_else(|| "unknown_engine".to_string())?;
    switch_engine(&app, target).await
}

/// Where the one-time forced move to zapret2 stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MigrationPhase {
    /// The boot task has not started it yet.
    Pending,
    Running,
    Done,
    /// The install is still on zapret1; `error` says why.
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineMigrationStatus {
    pub phase: MigrationPhase,
    pub error: Option<String>,
}

/// In-memory progress of the migration. The outcome itself is the
/// `zapret2_migration_done` flag in settings.
#[derive(Debug, Default)]
pub struct EngineMigration {
    running: bool,
    error: Option<String>,
}

pub fn migration_status(state: &AppState) -> EngineMigrationStatus {
    if settings::load().zapret2_migration_done {
        return EngineMigrationStatus {
            phase: MigrationPhase::Done,
            error: None,
        };
    }
    let migration = util::lock_mutex(&state.engine_migration);
    let phase = if migration.running {
        MigrationPhase::Running
    } else if migration.error.is_some() {
        MigrationPhase::Failed
    } else {
        MigrationPhase::Pending
    };
    EngineMigrationStatus {
        phase,
        error: migration.error.clone(),
    }
}

fn emit_migration_status(app: &AppHandle, state: &AppState) {
    let _ = app.emit("engine-migration", migration_status(state));
}

/// The migration usually runs seconds after logon, when the network may not
/// be up yet. A download that fails right away is tried again; a failure that
/// took long (a stalled connection) or happened after the download is final.
async fn switch_to_zapret2_with_retry(app: &AppHandle) -> Result<settings::Settings, String> {
    const ATTEMPTS: u32 = 3;
    const QUICK_FAILURE: Duration = Duration::from_secs(20);

    let mut attempt = 1;
    loop {
        let started = Instant::now();
        let error = match switch_engine(app, Engine::Zapret2).await {
            Ok(switched) => return Ok(switched.settings),
            Err(error) => error,
        };
        let download_failed = !Engine::Zapret2.is_installed();
        if attempt >= ATTEMPTS || !download_failed || started.elapsed() > QUICK_FAILURE {
            return Err(error);
        }
        logs::warn(
            "zapret",
            &format!("zapret2 download failed (attempt {attempt}/{ATTEMPTS}), retrying: {error}"),
        );
        tokio::time::sleep(Duration::from_secs(5 * u64::from(attempt))).await;
        attempt += 1;
    }
}

/// Moves an install that updated from 0.6.3 or older onto zapret2, once.
/// Runs on app start and again when the user retries from Settings. On
/// failure the install stays on zapret1 and the error is kept for the UI.
pub async fn run_zapret2_migration(app: &AppHandle) -> Result<settings::Settings, String> {
    let state = app.state::<AppState>();
    let current = settings::load();
    if current.zapret2_migration_done {
        return Ok(current);
    }
    {
        let mut migration = util::lock_mutex(&state.engine_migration);
        if migration.running {
            return Err("engine_migration_running".into());
        }
        migration.running = true;
        migration.error = None;
    }
    emit_migration_status(app, &state);
    logs::append(
        "zapret",
        &format!(
            "Migrating to zapret2 (active engine: {})",
            current.engine.as_str()
        ),
    );

    let result = match current.engine {
        Engine::Zapret1 => switch_to_zapret2_with_retry(app).await,
        // Already there (the 0.6.3 beta): nothing to move, only record it.
        Engine::Zapret2 => settings::update(|s| {
            s.zapret2_migration_done = true;
            s.migrated_from_zapret1 = false;
        }),
    };

    {
        let mut migration = util::lock_mutex(&state.engine_migration);
        migration.running = false;
        migration.error = result.as_ref().err().cloned();
    }
    match &result {
        Ok(_) => logs::append("zapret", "Migration to zapret2 finished"),
        Err(error) => logs::error(
            "zapret",
            &format!("migration to zapret2 failed, staying on zapret1: {error}"),
        ),
    }
    emit_migration_status(app, &state);
    result
}

#[tauri::command]
pub fn get_engine_migration(state: State<'_, AppState>) -> EngineMigrationStatus {
    migration_status(&state)
}

#[tauri::command]
pub async fn retry_engine_migration(app: AppHandle) -> Result<settings::Settings, String> {
    run_zapret2_migration(&app).await
}

/// The user reached the last step of the mandatory tour. This is the only
/// place that marks it seen, together with this version's changelog.
#[tauri::command]
pub fn complete_onboarding(app: AppHandle) -> Result<settings::Settings, String> {
    let version = app.package_info().version.to_string();
    settings::update(|s| {
        s.onboarding_v2_seen = true;
        s.last_seen_changelog_version = Some(version);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bats(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn switching_keeps_the_engines_own_strategy_when_it_is_still_on_disk() {
        let available = bats(&["general.bat", "general (ALT).bat", "general (ALT5).bat"]);
        assert_eq!(
            pick_strategy(
                Some("general (ALT).bat"),
                Some("general (ALT5).bat"),
                &available
            )
            .as_deref(),
            Some("general (ALT).bat")
        );
    }

    #[test]
    fn first_switch_takes_the_namesake_of_the_previous_engines_strategy() {
        let available = bats(&["general.bat", "general (ALT).bat", "general (ALT5).bat"]);
        // Never used this engine before: no selection of its own.
        assert_eq!(
            pick_strategy(None, Some("general (ALT5).bat"), &available).as_deref(),
            Some("general (ALT5).bat")
        );
        // A selection whose file is gone counts as none. The name comes back
        // the way it is spelled on disk.
        assert_eq!(
            pick_strategy(Some("removed.bat"), Some("GENERAL (alt5).bat"), &available).as_deref(),
            Some("general (ALT5).bat")
        );
    }

    #[test]
    fn without_a_namesake_the_switch_falls_back_to_general_then_the_first() {
        let available = bats(&["general (ALT).bat", "general.bat"]);
        assert_eq!(
            pick_strategy(None, Some("general (FAKE TLS AUTO).bat"), &available).as_deref(),
            Some("general.bat")
        );
        assert_eq!(
            pick_strategy(None, None, &bats(&["custom.bat", "other.bat"])).as_deref(),
            Some("custom.bat")
        );
        assert_eq!(pick_strategy(Some("general.bat"), None, &[]), None);
    }
}
