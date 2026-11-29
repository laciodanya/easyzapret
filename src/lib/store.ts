import { create } from "zustand";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { api } from "./api";
import i18n, { systemLanguage } from "../i18n";
import { toast } from "./toast";
import { getStatus } from "./status";
import { createSerialQueue } from "./serialQueue";
import type {
  AppInfo,
  AppUpdateStatus,
  AutopilotEvent,
  AutopilotSettings,
  AutostartSettings,
  ComponentsState,
  DataUpdateStatus,
  FullStatus,
  ServiceHealth,
  Settings,
  UpdateStatus,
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

interface AppStore {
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
  zapret2TourOpen: boolean;
  serviceHealth: Record<string, ServiceHealth>;
  serviceCheckedAt: Date | null;
  serviceChecking: boolean;

  setPage: (page: Page) => void;
  setZapretTab: (tab: ZapretTab) => void;
  openZapret2Tour: () => void;
  closeZapret2Tour: () => void;
  init: () => Promise<void>;
  refreshStatus: () => Promise<void>;
  refreshComponents: () => Promise<void>;
  refreshStrategies: () => Promise<void>;
  updateSettings: (patch: Partial<Settings>) => Promise<void>;
  updateAutostart: (patch: Partial<AutostartSettings>) => Promise<void>;
  checkUpdates: () => Promise<void>;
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
    engine: raw.engine === "zapret2" ? "zapret2" : "zapret1",
    selectedStrategyZapret2: raw.selectedStrategyZapret2 ?? null,
    zapret2Version: raw.zapret2Version ?? null,
    zapret2TourSeen: !!raw.zapret2TourSeen,
    autopilot: { ...defaultAutopilot(), ...raw.autopilot },
    autostart,
  };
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
  zapret2TourOpen: false,
  serviceHealth: {},
  serviceCheckedAt: null,
  serviceChecking: false,

  setPage: (page) => set({ page }),
  setZapretTab: (zapretTab) => set({ zapretTab, page: "zapret" }),
  openZapret2Tour: () => set({ zapret2TourOpen: true }),
  closeZapret2Tour: () => {
    set({ zapret2TourOpen: false, page: "home" });
    void api.dismissZapret2Tour().then((raw) => {
      set({ settings: mergeSettings(raw) });
    });
  },

  init: async () => {
    try {
      const [appInfo, rawSettings, components] = await Promise.all([
        api.getAppInfo(),
        api.getSettings(),
        api.getComponentsState(),
      ]);
      const settings = mergeSettings(rawSettings);
      const lang = settings.language ?? systemLanguage();
      if (i18n.language !== lang) await i18n.changeLanguage(lang);
      applyTheme(settings.theme);

      const showWhatsNew = settings.lastSeenChangelogVersion !== appInfo.version;

      set({
        appInfo,
        settings,
        components,
        showSetup: !components.zapretInstalled || !components.tgInstalled,
        showWhatsNew,
        ready: true,
        initError: false,
      });

      void get().refreshStatus();
      void get().refreshStrategies();
      if (settings.checkUpdatesOnStart) {
        // Wait for WhatsNew/setup first; then open the updates modal if needed.
        window.setTimeout(() => get().checkUpdates().catch(() => {}), 4500);
      }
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
      if (settings && !activeStrategy(settings) && strategies.length > 0) {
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
