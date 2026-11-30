//! Active zapret engine selection (zapret1 / winws vs zapret2 / winws2).

use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::{logs, paths, settings, AppState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Engine {
    #[default]
    Zapret1,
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
    pub show_tour: bool,
    pub settings: settings::Settings,
}

/// Stops our service and both of our engine exes. Returns an error with the
/// surviving PID when the old instance is still alive. Does not kill a
/// winws that belongs to another install.
pub fn teardown_both_engines(state: &AppState) -> Result<(), String> {
    super::service::release_for_engine_switch(state)
}

#[tauri::command]
pub async fn set_zapret_engine(
    app: AppHandle,
    state: State<'_, AppState>,
    engine: String,
) -> Result<EngineSwitchResult, String> {
    let target = Engine::parse(&engine).ok_or_else(|| "unknown_engine".to_string())?;

    if state.tests_running.load(Ordering::SeqCst) {
        return Err("zapret_tests_running".into());
    }
    if state.files_busy.load(Ordering::SeqCst) {
        return Err("files_busy".into());
    }
    if state.autopilot_busy.load(Ordering::SeqCst) {
        return Err("autopilot_busy".into());
    }

    let previous = active();
    // Decide before teardown. A foreign zapret service is left alone, and a
    // failure here does not stop the engine that is still running.
    let service_was_running = super::service::prepare_managed_service_switch()?;
    let previous_strategy_for_service = if service_was_running.is_some() {
        super::service::service_strategy()
            .map(|name| format!("{name}.bat"))
            .or_else(|| selected_strategy(previous))
    } else {
        None
    };

    // Install before teardown so a failed download does not leave the user
    // with both engines stopped and the toggle still on Zapret 1.
    if target == Engine::Zapret2 && !target.is_installed() {
        crate::updates::install_zapret2(app.clone()).await?;
    }

    if !target.is_installed() {
        return Err(match target {
            Engine::Zapret1 => "zapret1_not_installed".into(),
            Engine::Zapret2 => "zapret2_not_installed".into(),
        });
    }

    let _lifecycle = super::process::lock_lifecycle();
    if state.tests_running.load(Ordering::SeqCst) {
        return Err("zapret_tests_running".into());
    }
    if state.files_busy.load(Ordering::SeqCst) {
        return Err("files_busy".into());
    }
    {
        let owned = state.inner();
        teardown_both_engines(owned)?;
    }

    // Prefer an existing per-engine strategy; otherwise pick general.bat / first.
    let fallback_bat = previous_strategy_for_service
        .clone()
        .filter(|name| target.root_dir().join(name).is_file())
        .or_else(|| {
            super::strategy::list_strategies_for(target)
                .ok()
                .and_then(|list| {
                    list.iter()
                        .find(|s| s.eq_ignore_ascii_case("general.bat"))
                        .cloned()
                        .or_else(|| list.into_iter().next())
                })
        });

    let fallback_ready = fallback_bat.clone();
    if let Some(was_running) = service_was_running {
        let bat = match selected_strategy(target)
            .filter(|name| target.root_dir().join(name).is_file())
            .or(fallback_ready)
        {
            Some(bat) => bat,
            None => {
                restore_previous_service(
                    previous,
                    previous_strategy_for_service.as_deref(),
                    was_running,
                );
                return Err("no strategy file to configure the zapret service".into());
            }
        };
        if let Err(e) = super::service::configure_zapret_service_for(target, &bat, false) {
            restore_previous_service(
                previous,
                previous_strategy_for_service.as_deref(),
                was_running,
            );
            return Err(format!("failed to update the zapret service: {e}"));
        }
        if was_running {
            match super::service::start_installed_service_for(target) {
                Ok(pid) => super::process::remember_service_launch(&state, target, &bat, pid),
                Err(e) => {
                    restore_previous_service(
                        previous,
                        previous_strategy_for_service.as_deref(),
                        true,
                    );
                    return Err(format!(
                        "failed to start the zapret service after the engine switch: {e}"
                    ));
                }
            }
        }
    }

    let mut show_tour = false;
    let next_settings = match settings::update(|s| {
        s.engine = target;
        if target == Engine::Zapret2 && !s.zapret2_tour_seen {
            show_tour = true;
        }
        let has_strategy = match target {
            Engine::Zapret1 => s.selected_strategy.is_some(),
            Engine::Zapret2 => s.selected_strategy_zapret2.is_some(),
        };
        if !has_strategy {
            if let Some(bat) = &fallback_bat {
                match target {
                    Engine::Zapret1 => s.selected_strategy = Some(bat.clone()),
                    Engine::Zapret2 => s.selected_strategy_zapret2 = Some(bat.clone()),
                }
            }
        }
    }) {
        Ok(settings) => settings,
        Err(e) => {
            if let Some(was_running) = service_was_running {
                restore_previous_service(
                    previous,
                    previous_strategy_for_service.as_deref(),
                    was_running,
                );
            }
            return Err(e);
        }
    };

    let service_reinstalled = service_was_running.is_some();

    logs::append(
        "zapret",
        &format!(
            "Engine switched {} → {} (service_reinstalled={service_reinstalled})",
            previous.as_str(),
            target.as_str()
        ),
    );

    Ok(EngineSwitchResult {
        engine: target,
        installed: true,
        service_reinstalled,
        show_tour,
        settings: next_settings,
    })
}

fn restore_previous_service(previous: Engine, strategy: Option<&str>, was_running: bool) {
    let Some(strategy) = strategy.filter(|name| previous.root_dir().join(name).is_file()) else {
        logs::error(
            "zapret",
            "could not restore the previous zapret service: strategy file is missing",
        );
        return;
    };
    if let Err(e) = super::service::configure_zapret_service_for(previous, strategy, was_running) {
        logs::error(
            "zapret",
            &format!("failed to restore the previous zapret service: {e}"),
        );
    }
}

#[tauri::command]
pub fn dismiss_zapret2_tour() -> Result<settings::Settings, String> {
    settings::update(|s| s.zapret2_tour_seen = true)
}
