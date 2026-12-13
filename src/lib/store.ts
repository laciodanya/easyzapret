import { create } from "zustand";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { api } from "./api";
import i18n, { systemLanguage } from "../i18n";
import { engineInstalled } from "./engine";
import { toast } from "./toast";
import { getStatus } from "./status";
import { createSerialQueue } from "./serialQueue";
import type {
  AppInfo,
  AppUpdateStatus,
  AutopilotEvent,
  AutopilotSettings,
  AutostartSettings,
  ComponentId,
  ComponentsState,
  DataUpdateStatus,
  EngineMigrationStatus,
  EngineSwitchResult,
  FullStatus,
  MigrationPhase,
  ServiceHealth,
  Settings,
  UpdateStatus,
  ZapretEngine,
} from "./types";

export type Page =
  | "home"
  | "zapret"
  | "autopilot"
  | "telegram"
  | "warp"
  | "logs"
  | "settings";

export type ZapretTab = "service" | "tests" | "lists";

const THEME_KEY = "easyzapret-theme";
/** Services shown on the home screen and re-checked on demand. */
export const HOME_SERVICES = ["discord", "youtube", "telegram", "cloudflare"] as const;

// Settings are sent as a full snapshot. Serialize writes so two quick toggles
// cannot arrive at the backend out of order and silently restore an older one.
const enqueueSettingsWrite = createSerialQueue();
let settingsRevision = 0;

export interface AppStore {
  page: Page;
  zapretTab: ZapretTab;
  ready: boolean;
  initError: boolean;
  appInfo: AppInfo | null;
  settings: Settings | null;
  components: ComponentsState | null;
  status: FullStatus | null;
  strategies: string[];
  updates: UpdateStatus[] | null;
  dataUpdates: DataUpdateStatus[] | null;
  appUpdate: AppUpdateStatus | null;
  updatesCheckedAt: Date | null;
  updatesError: boolean;
  showSetup: boolean;
  showUpdatesModal: boolean;
  showWhatsNew: boolean;
  /** Last known state of the one-time move to the new engine. */
  migration: EngineMigrationStatus | null;
  /** The user closed the "migration failed" screen and stays on the legacy engine. */
  migrationErrorDismissed: boolean;
  /** An engine switch is in flight. */
  engineSwitching: boolean;
  /** Zapret is being started or stopped from the home screen. */
  zapretToggling: boolean;
  /** Component whose files are being downloaded and swapped. */
  installingComponent: ComponentId | null;
  serviceHealth: Record<string, ServiceHealth>;
  serviceCheckedAt: Date | null;
  serviceChecking: boolean;

  setPage: (page: Page) => void;
  setZapretTab: (tab: ZapretTab) => void;
  init: () => Promise<void>;
  refreshStatus: () => Promise<void>;
  refreshComponents: () => Promise<void>;
  refreshStrategies: () => Promise<void>;
  updateSettings: (patch: Partial<Settings>) => Promise<void>;
  updateAutostart: (patch: Partial<AutostartSettings>) => Promise<void>;
  checkUpdates: () => Promise<void>;
  /** Makes `target` the active engine and reloads everything that depends on it. */
  switchEngine: (target: ZapretEngine) => Promise<EngineSwitchResult>;
  /** Downloads and installs a component, then reloads components and strategies. */
  installComponent: (component: ComponentId) => Promise<void>;
  retryMigration: () => Promise<void>;
  dismissMigrationError: () => void;
  /** The user reached the end of the mandatory tour. */
  completeOnboarding: () => Promise<void>;
  dismissSetup: () => void;
  openUpdatesModal: () => void;
  dismissUpdatesModal: () => void;
  dismissWhatsNew: () => Promise<void>;
  checkServices: () => Promise<boolean>;
}

function resolveTheme(theme: string): "light" | "dark" {
  if (theme === "light") return "light";
  // "purple" is the pre-0.6 name of the dark theme.
  if (theme === "dark" || theme === "purple") return "dark";
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

export function applyTheme(theme: string) {
  const root = document.documentElement;
  const resolved = resolveTheme(theme);
  root.classList.toggle("dark", resolved === "dark");
  root.style.background = "";
  try {
    localStorage.setItem(THEME_KEY, theme === "purple" ? "dark" : theme);
  } catch {
    /* private mode */
  }
}

window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
  const theme = useStore.getState().settings?.theme ?? "system";
  if (theme === "system") applyTheme("system");
});

function defaultAutopilot(): AutopilotSettings {
  return {
    enabled: false,
    intervalMinutes: 15,
    policy: "stability",
    switchMode: "rotate_policy",
    allowedStrategies: [],
    maxTestStrategies: 6,
    autoSwitchStrategy: true,
    minHealthPercent: 60,
    probeDiscord: true,
    probeYoutube: true,
    probeCloudflare: true,
    probeGoogle: false,
    probeTelegram: false,
    deepCheck: true,
    autoEnableWarp: false,
    notifyOnSwitch: true,
    notifyOnDegraded: true,
    maxSwitchesPerHour: 3,
    onlyWhenZapretRunning: true,
  };
}

function defaultAutostart(): AutostartSettings {
  return {
    launchAtLogin: true,
    autoStartZapret: false,
    autoStartWarp: false,
    autoStartTg: false,
    startMinimized: false,
  };
}

export function mergeSettings(raw: Settings): Settings {
  const autostart = { ...defaultAutostart(), ...raw.autostart };
  if (autostart.autoStartWarp) {
    autostart.autoStartZapret = true;
  }
  return {
    ...raw,
    engine: raw.engine === "zapret1" ? "zapret1" : "zapret2",
    selectedStrategyZapret2: raw.selectedStrategyZapret2 ?? null,
    zapret2Version: raw.zapret2Version ?? null,
    zapret2MigrationDone: !!raw.zapret2MigrationDone,
    migratedFromZapret1: !!raw.migratedFromZapret1,
    onboardingV2Seen: !!raw.onboardingV2Seen,
    autopilot: { ...defaultAutopilot(), ...raw.autopilot },
    autostart,
  };
}

/** Where the one-time move to the new engine stands. The settings flag wins. */
export function migrationPhase(s: Pick<AppStore, "settings" | "migration">): MigrationPhase {
  if (s.settings?.zapret2MigrationDone) return "done";
  return s.migration?.phase ?? "pending";
}

/** Blocking screen shown while the migration runs or after it failed. */
export function migrationScreen(s: AppStore): "running" | "failed" | null {
  if (!s.ready || s.initError || !s.settings) return null;
  const phase = migrationPhase(s);
  switch (phase) {
    case "pending":
    case "running":
      return "running";
    case "failed":
      return s.migrationErrorDismissed ? null : "failed";
    case "done":
      return null;
    default: {
      const _exhaustive: never = phase;
      return _exhaustive;
    }
  }
}

/**
 * The mandatory tour is due: the install is on the new engine, its files are
 * on disk, and the user has not finished the tour yet.
 */
export function tourDue(s: AppStore): boolean {
  return (
    s.ready &&
    !s.initError &&
    !s.showSetup &&
    !!s.settings &&
    !s.settings.onboardingV2Seen &&
    s.settings.engine === "zapret2" &&
    migrationPhase(s) === "done" &&
    !!s.components?.zapret2Installed
  );
}

/** The migration screen or the tour owns the window; other modals wait. */
export function onboardingBlocking(s: AppStore): boolean {
  return migrationScreen(s) !== null || tourDue(s);
}

/**
 * Something is using the engine files or the bypass right now, so the engine
 * must not be switched: a switch, a start or stop, an install, a strategy
 * test, an autopilot check, or the migration itself.
 */
export function engineControlsBusy(s: AppStore): boolean {
  const phase = migrationPhase(s);
  return (
    !s.settings ||
    s.engineSwitching ||
    s.zapretToggling ||
    s.installingComponent !== null ||
    phase === "pending" ||
    phase === "running" ||
    !!s.status?.testsRunning ||
    !!s.status?.autopilot?.checking ||
    !!s.status?.autopilot?.switching
  );
}

function needsSetup(settings: Settings, components: ComponentsState | null): boolean {
  return !engineInstalled(components, settings.engine) || !components?.tgInstalled;
}

function migrationSettled(status: EngineMigrationStatus): boolean {
  return status.phase === "done" || status.phase === "failed";
}

/** Polls until the boot migration has finished one way or the other. */
async function waitForMigration(): Promise<EngineMigrationStatus> {
  for (;;) {
    try {
      const status = await api.getEngineMigration();
      useStore.setState({ migration: status });
      if (migrationSettled(status)) return status;
    } catch {
      /* backend busy */
    }
    await new Promise((resolve) => window.setTimeout(resolve, 700));
  }
}

/** Reloads everything that an engine change replaces. */
async function reloadEngineState(): Promise<void> {
  const [rawSettings, components] = await Promise.all([
    api.getSettings(),
    api.getComponentsState(),
  ]);
  useStore.setState({ settings: mergeSettings(rawSettings), components });
  await Promise.all([useStore.getState().refreshStrategies(), useStore.getState().refreshStatus()]);
}

/**
 * Brings components, strategies and status up to date after a switch or an
 * install. A failed refresh never turns a finished operation into an error.
 */
async function refreshAfterEngineWork(): Promise<void> {
  const state = useStore.getState();
  await Promise.all([
    state.refreshComponents().catch(() => {}),
    state.refreshStrategies(),
    state.refreshStatus(),
  ]);
}

/** The update check waits its turn while the migration screen or the tour is up. */
function scheduleStartupUpdateCheck() {
  const attempt = () => {
    const state = useStore.getState();
    if (onboardingBlocking(state)) {
      window.setTimeout(attempt, 3000);
      return;
    }
    void state.checkUpdates();
  };
  window.setTimeout(attempt, 4500);
}

/** Runs once the engine is known for good: after the migration has settled. */
function finishStartup() {
  const { settings, components, appInfo } = useStore.getState();
  if (!settings || !appInfo) return;
  useStore.setState({
    showSetup: needsSetup(settings, components),
    // The tour covers this release; "what's new" returns with the next one.
    showWhatsNew:
      settings.onboardingV2Seen && settings.lastSeenChangelogVersion !== appInfo.version,
  });
  if (settings.checkUpdatesOnStart) scheduleStartupUpdateCheck();
}

/** Strategy field for the currently selected engine. */
export function activeStrategy(settings: Settings | null): string | null {
  if (!settings) return null;
  return settings.engine === "zapret2"
    ? settings.selectedStrategyZapret2
    : settings.selectedStrategy;
}

export function strategyPatchForEngine(
  engine: Settings["engine"],
  strategy: string | null,
): Partial<Settings> {
  return engine === "zapret2"
    ? { selectedStrategyZapret2: strategy }
    : { selectedStrategy: strategy };
}

export const useStore = create<AppStore>((set, get) => ({
  page: "home",
  zapretTab: "service",
  ready: false,
  initError: false,
  appInfo: null,
  settings: null,
  components: null,
  status: null,
  strategies: [],
  updates: null,
  dataUpdates: null,
  appUpdate: null,
  updatesCheckedAt: null,
  updatesError: false,
  showSetup: false,
  showUpdatesModal: false,
  showWhatsNew: false,
  migration: null,
  migrationErrorDismissed: false,
  engineSwitching: false,
  zapretToggling: false,
  installingComponent: null,
  serviceHealth: {},
  serviceCheckedAt: null,
  serviceChecking: false,

  setPage: (page) => set({ page }),
  setZapretTab: (zapretTab) => set({ zapretTab, page: "zapret" }),

  init: async () => {
    try {
      const [appInfo, rawSettings, components, migration] = await Promise.all([
        api.getAppInfo(),
        api.getSettings(),
        api.getComponentsState(),
        api.getEngineMigration(),
      ]);
      const settings = mergeSettings(rawSettings);
      const lang = settings.language ?? systemLanguage();
      if (i18n.language !== lang) await i18n.changeLanguage(lang);
      applyTheme(settings.theme);

      set({ appInfo, settings, components, migration, ready: true, initError: false });
      void get().refreshStatus();

      // The backend may still be moving this install to the new engine. The
      // setup dialog, the tour and the update check wait for the outcome.
      void (async () => {
        const waited = !migrationSettled(migration);
        const outcome = waited ? await waitForMigration() : migration;
        const stale = outcome.phase === "done" && !get().settings?.zapret2MigrationDone;
        if (waited || stale) {
          await reloadEngineState().catch(() => {});
        } else {
          void get().refreshStrategies();
        }
        finishStartup();
      })();
    } catch {
      set({ ready: true, initError: true });
    }
  },

  refreshStatus: async () => {
    try {
      const status = await getStatus();
      set({ status });
    } catch {
      /* backend busy */
    }
  },

  refreshComponents: async () => {
    const components = await api.getComponentsState();
    set({ components });
  },

  refreshStrategies: async () => {
    try {
      const strategies = await api.listStrategies();
      set({ strategies });
      const { settings } = get();
      // Nothing selected yet, or the selected strategy is gone from the tree:
      // a new release can drop one (2.0.0 dropped the "YouTube WS" ones).
      const selected = activeStrategy(settings);
      if (settings && strategies.length > 0 && (!selected || !strategies.includes(selected))) {
        const general = strategies.find((s) => s.toLowerCase() === "general.bat");
        await get().updateSettings(
          strategyPatchForEngine(settings.engine, general ?? strategies[0]),
        );
      }
    } catch {
      set({ strategies: [] });
    }
  },

  updateSettings: async (patch) => {
    const current = get().settings;
    if (!current) return;
    const revision = ++settingsRevision;
    const settings = mergeSettings({ ...current, ...patch });
    set({ settings });
    try {
      const saved = await enqueueSettingsWrite(() => api.patchSettings(patch));
      if (revision === settingsRevision) set({ settings: mergeSettings(saved) });
      if (patch.theme) applyTheme(patch.theme);
      if (patch.language !== undefined) {
        await i18n.changeLanguage(patch.language ?? systemLanguage());
        api.refreshTray().catch(() => {});
      }
    } catch (e) {
      if (revision === settingsRevision) set({ settings: current });
      throw e;
    }
  },

  updateAutostart: async (patch) => {
    const current = get().settings;
    if (!current) return;
    const revision = ++settingsRevision;
    const previous = current.autostart;
    const next = { ...current.autostart, ...patch };
    if (next.autoStartWarp) next.autoStartZapret = true;
    const settings = mergeSettings({ ...current, autostart: next });
    set({ settings });
    try {
      const saved = await enqueueSettingsWrite(async () => {
        let launchChanged = false;
        if (patch.launchAtLogin !== undefined) {
          await api.setLaunchAtLogin(patch.launchAtLogin);
          launchChanged = true;
        }
        const hasOtherChanges = Object.keys(patch).some((key) => key !== "launchAtLogin");
        if (!hasOtherChanges) return null;
        try {
          return await api.patchSettings({ autostart: patch });
        } catch (error) {
          if (launchChanged) {
            await api.setLaunchAtLogin(previous.launchAtLogin).catch(() => {});
          }
          throw error;
        }
      });
      if (saved && revision === settingsRevision) set({ settings: mergeSettings(saved) });
    } catch (e) {
      if (revision === settingsRevision) {
        set({ settings: { ...current, autostart: previous } });
      }
      throw e;
    }
  },

  checkUpdates: async () => {
    try {
      const [updates, appUpdate, dataUpdates] = await Promise.all([
        api.checkUpdates(),
        api.checkAppUpdate().catch(() => null),
        api.checkDataUpdates().catch(() => null),
      ]);
      const hasErrors = updates.every((u) => u.error) && (!appUpdate || !!appUpdate.error);
      set({
        updates,
        dataUpdates,
        appUpdate,
        updatesCheckedAt: new Date(),
        updatesError: hasErrors,
      });
    } catch {
      set({ updatesCheckedAt: new Date(), updatesError: true });
    }
  },

  switchEngine: async (target) => {
    set({ engineSwitching: true });
    try {
      const result = await api.setZapretEngine(target);
      set({ settings: mergeSettings(result.settings) });
      await refreshAfterEngineWork();
      return result;
    } catch (e) {
      // The switch may have stopped the previous engine or installed the
      // target before it failed — do not keep showing a stale state.
      void refreshAfterEngineWork();
      throw e;
    } finally {
      set({ engineSwitching: false });
    }
  },

  installComponent: async (component) => {
    set({ installingComponent: component });
    try {
      await api.installComponent(component);
      await refreshAfterEngineWork();
    } finally {
      set({ installingComponent: null });
    }
  },

  retryMigration: async () => {
    set({ migration: { phase: "running", error: null }, migrationErrorDismissed: false });
    try {
      const raw = await api.retryEngineMigration();
      set({ settings: mergeSettings(raw), migration: { phase: "done", error: null } });
    } catch (e) {
      const status = await api.getEngineMigration().catch(() => null);
      set({
        migration:
          status && migrationSettled(status) ? status : { phase: "failed", error: String(e) },
      });
    }
    await reloadEngineState().catch(() => {});
  },

  dismissMigrationError: () => set({ migrationErrorDismissed: true }),

  completeOnboarding: async () => {
    const raw = await api.completeOnboarding();
    set({ settings: mergeSettings(raw), showWhatsNew: false, page: "home" });
  },

  dismissSetup: () => set({ showSetup: false }),
  openUpdatesModal: () => set({ showUpdatesModal: true }),
  dismissUpdatesModal: () => set({ showUpdatesModal: false }),

  dismissWhatsNew: async () => {
    const { appInfo } = get();
    if (appInfo) {
      await get().updateSettings({ lastSeenChangelogVersion: appInfo.version });
    }
    set({ showWhatsNew: false });
  },

  checkServices: async () => {
    if (get().serviceChecking) return false;
    set({ serviceChecking: true });
    try {
      const result = await api.checkServices([...HOME_SERVICES]);
      set({
        serviceHealth: Object.fromEntries(result.map((r) => [r.id, r])),
        serviceCheckedAt: new Date(),
      });
      return true;
    } catch {
      return false;
    } finally {
      set({ serviceChecking: false });
    }
  },
}));

/** Autopilot toast notifications — wired once at app mount. */
export function setupAutopilotListener() {
  let unlisten: UnlistenFn | null = null;
  const bare = (name: string) => name.replace(/\.bat$/i, "");
  listen<AutopilotEvent>("autopilot-event", (e) => {
    const ev = e.payload;
    switch (ev.kind) {
      case "strategy_changed":
        if (ev.toStrategy) {
          useStore.setState((state) => ({
            settings: state.settings
              ? {
                  ...state.settings,
                  ...strategyPatchForEngine(state.settings.engine, ev.toStrategy),
                }
              : state.settings,
          }));
        }
        break;
      case "strategy_switched":
        if (ev.fromStrategy && ev.toStrategy) {
          useStore.setState((state) => ({
            settings: state.settings
              ? {
                  ...state.settings,
                  ...strategyPatchForEngine(state.settings.engine, ev.toStrategy),
                }
              : state.settings,
          }));
          toast(
            i18n.t("autopilot.toastSwitch", { from: bare(ev.fromStrategy), to: bare(ev.toStrategy) }),
            "info",
          );
        }
        break;
      case "health_degraded":
        toast(i18n.t("autopilot.toastDegraded", { percent: ev.healthPercent ?? 0 }), "fail");
        break;
      case "no_fix":
        toast(i18n.t("autopilot.toastNoFix"), "fail");
        break;
      case "network_changed":
        toast(i18n.t("autopilot.toastNetworkChanged"), "info");
        break;
      default:
        break;
    }
  }).then((u) => {
    unlisten = u;
  });
  return () => {
    unlisten?.();
  };
}
