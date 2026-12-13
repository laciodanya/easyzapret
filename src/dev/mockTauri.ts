/**
 * Development-only stand-in for the Tauri backend, so the interface can be
 * opened in a regular browser (`npm run dev`) for design and layout work.
 * It is only called when `import.meta.env.DEV` is true and is dropped from
 * production builds.
 */

type Handler = (args: Record<string, unknown>) => unknown;

type MockWindow = Window & { __TAURI_INTERNALS__?: unknown };

function mergeObject(target: Record<string, unknown>, patch: Record<string, unknown>) {
  for (const [key, value] of Object.entries(patch)) {
    const current = target[key];
    if (
      value &&
      current &&
      typeof value === "object" &&
      typeof current === "object" &&
      !Array.isArray(value) &&
      !Array.isArray(current)
    ) {
      mergeObject(current as Record<string, unknown>, value as Record<string, unknown>);
    } else {
      target[key] = value;
    }
  }
}

const STRATEGIES = [
  "general.bat",
  "general (ALT).bat",
  "general (ALT2).bat",
  "general (ALT3).bat",
  "general (ALT4).bat",
  "general (ALT5).bat",
  "general (FAKE TLS AUTO).bat",
  "general (FAKE TLS AUTO ALT).bat",
  "general (SIMPLE FAKE).bat",
  "general (SIMPLE FAKE ALT).bat",
];

const APP_VERSION = "0.6.4";
const ZAPRET2_PIN = "2.0.0";
const LEGACY_PIN = "1.10.4";

/**
 * What the preview starts as, picked with a query parameter:
 *   (none)         an install updating from 0.6.3: migration screen, then the tour
 *   ?migrate=fail  the same, but the migration fails first (Retry succeeds)
 *   ?fresh         a fresh install: setup dialog, then the tour
 *   ?legacy        the legacy engine is on, tour already seen
 *   ?seen          the new engine is on, tour already seen
 */
const query = new URLSearchParams(window.location.search);
const scenario = query.has("seen")
  ? "seen"
  : query.has("legacy")
    ? "legacy"
    : query.has("fresh")
      ? "fresh"
      : "upgrade";
const upgrading = scenario === "upgrade";

const state = {
  zapretRunning: scenario !== "fresh",
  tgRunning: false,
  warpConnected: false,
  warpMode: "warp",
  youtubeWsMode: "ws-disorder",
  autopilotEnabled: true,
  testsRunning: false,
  zapretInstalled: scenario !== "fresh",
  tgInstalled: scenario !== "fresh",
  migration: { phase: upgrading ? "pending" : "done", error: null as string | null },
  migrationFailsOnce: query.get("migrate") === "fail",
  settings: {
    language: "ru",
    theme: "system",
    engine: upgrading || scenario === "legacy" ? "zapret1" : "zapret2",
    selectedStrategy: "general (ALT5).bat",
    selectedStrategyZapret2: "general.bat",
    zapretVersion: scenario === "fresh" ? null : LEGACY_PIN,
    zapret2Version: upgrading || scenario === "fresh" ? null : ZAPRET2_PIN,
    tgVersion: scenario === "fresh" ? null : "1.4.2",
    checkUpdatesOnStart: true,
    autopilot: {
      enabled: true,
      intervalMinutes: 15,
      policy: "stability",
      switchMode: "rotate_policy",
      allowedStrategies: [] as string[],
      maxTestStrategies: 6,
      autoSwitchStrategy: true,
      minHealthPercent: 60,
      probeDiscord: true,
      probeYoutube: true,
      probeCloudflare: true,
      probeGoogle: false,
      probeTelegram: true,
      deepCheck: true,
      autoEnableWarp: false,
      notifyOnSwitch: true,
      notifyOnDegraded: true,
      maxSwitchesPerHour: 3,
      onlyWhenZapretRunning: true,
    },
    autostart: {
      launchAtLogin: true,
      autoStartZapret: false,
      autoStartWarp: false,
      autoStartTg: false,
      startMinimized: false,
    },
    // Finishing the tour is what records this version's changelog as seen.
    lastSeenChangelogVersion: scenario === "seen" || scenario === "legacy" ? APP_VERSION : "0.6.3",
    zapret2MigrationDone: !upgrading,
    migratedFromZapret1: scenario === "legacy",
    onboardingV2Seen: scenario === "seen" || scenario === "legacy",
  } as Record<string, unknown>,
};

function sleep(ms: number) {
  return new Promise((resolve) => window.setTimeout(resolve, ms));
}

/** Plays the download of a zapret tree the way the backend reports it. */
async function simulateInstall(component: string) {
  const total = 1_795_181;
  for (let step = 1; step <= 6; step += 1) {
    await sleep(220);
    emit("install-progress", {
      component,
      phase: "downloading",
      downloaded: Math.round((total * step) / 6),
      total,
    });
  }
  emit("install-progress", { component, phase: "extracting", downloaded: 0, total: 0 });
  await sleep(500);
}

/** The backend's one-time move from the legacy engine to the new one. */
async function runMigration() {
  if (state.migration.phase === "running" || state.settings.zapret2MigrationDone) return;
  state.migration = { phase: "running", error: null };
  if (state.settings.zapret2Version == null) await simulateInstall("zapret2");
  if (state.migrationFailsOnce) {
    state.migrationFailsOnce = false;
    state.migration = {
      phase: "failed",
      error:
        "network error: error sending request for url (https://api.github.com/repos/Flowseal/zapret-discord-youtube/releases/tags/2.0.0)",
    };
    throw new Error(state.migration.error ?? "");
  }
  await sleep(700);
  state.settings.zapret2Version = ZAPRET2_PIN;
  state.settings.engine = "zapret2";
  state.settings.zapret2MigrationDone = true;
  state.settings.migratedFromZapret1 = true;
  state.migration = { phase: "done", error: null };
}

const serviceHealth = (id: string, ok: number, total: number, avgMs: number | null, failed: string[] = []) => ({
  id,
  ok,
  total,
  avgMs,
  bulkBlocked: false,
  failed,
  state: ok === total ? "ok" : ok === 0 ? "down" : "partial",
});

function logText(name: string): string {
  const lines: Record<string, string[]> = {
    app: [
      "[2026-11-08 12:00:01] INFO  ==================== EasyZapret session ====================",
      "[2026-11-08 12:00:01] INFO  EasyZapret 0.6.0 · admin: yes",
      "[2026-11-08 12:00:02] INFO  system: Microsoft Windows [Version 10.0.26100.1]",
      "[2026-11-08 12:00:04] INFO  [ui] action: start_zapret {\"strategyFile\":\"general (ALT5).bat\"}",
      "[2026-11-08 12:00:09] WARN  winws.exe took 4.8s to initialise",
      "[2026-11-08 12:07:31] ERROR [ui] warp_connect failed: warp_not_installed",
      "[2026-11-08 12:07:40] INFO  settings saved: theme system → dark",
    ],
    autopilot: [
      "[2026-11-08 12:15:00] INFO  check: discord 5/5 · youtube 6/6 · cloudflare 3/3 → 100%",
      "[2026-11-08 12:30:00] WARN  check: youtube 2/6 → 66% (confirming in 15s)",
      "[2026-11-08 12:30:17] INFO  confirmed: youtube recovered on second check",
    ],
  };
  return (lines[name] ?? ["[2026-11-08 12:00:05] INFO  winws started"]).join("\n");
}

const handlers: Record<string, Handler> = {
  get_app_info: () => ({ version: APP_VERSION, dataDir: "C:\\EasyZapret", isAdmin: true, isWindows: true }),
  get_settings: () => state.settings,
  patch_settings: (a) => {
    mergeObject(state.settings, a.patch as Record<string, unknown>);
    return state.settings;
  },
  export_settings: () =>
    JSON.stringify(
      {
        format: "easyzapret-config",
        formatVersion: 2,
        exportedAt: new Date().toISOString(),
        exportedByVersion: APP_VERSION,
        settings: { ...state.settings },
        service: {
          gameFilterMode: "all",
          ipsetMode: "loaded",
          autoUpdateCheck: true,
          activeFakeDiscord: null,
          activeFakeGame: null,
        },
        lists: {
          "list-general-user.txt": "discord.com\n",
          "list-exclude-user.txt": "domain.example.abc\n",
          "ipset-exclude-user.txt": "203.0.113.113/32\n",
          "ipset-all.txt": "1.1.1.1/32\n",
        },
      },
      null,
      2,
    ),
  export_settings_key: () => "EZ-mockDevKey1",
  import_settings: (a) => {
    const raw = String(a.json ?? "{}").trim();
    if ((raw.startsWith("EZ-") || raw.startsWith("ez-")) && !raw.includes("{")) {
      return {
        settings: state.settings,
        listsWritten: 1,
        serviceApplied: true,
        warnings: [],
      };
    }
    const incoming = JSON.parse(raw) as Record<string, unknown>;
    const settingsBlob =
      incoming.format === "easyzapret-config" && incoming.settings
        ? (incoming.settings as Record<string, unknown>)
        : incoming;
    delete settingsBlob.easyzapretExportVersion;
    delete settingsBlob.zapretVersion;
    delete settingsBlob.tgVersion;
    mergeObject(state.settings, settingsBlob);
    const lists =
      incoming.lists && typeof incoming.lists === "object"
        ? Object.keys(incoming.lists as Record<string, unknown>).length
        : 0;
    return {
      settings: state.settings,
      listsWritten: lists,
      serviceApplied: Boolean(incoming.service),
      warnings: [],
    };
  },
  get_components_state: () => ({
    zapretInstalled: state.zapretInstalled,
    zapretVersion: state.zapretInstalled ? LEGACY_PIN : null,
    zapret2Installed: state.settings.zapret2Version != null,
    zapret2Version: state.settings.zapret2Version,
    tgInstalled: state.tgInstalled,
    tgVersion: state.tgInstalled ? "1.4.2" : null,
    dataDir: "C:\\EasyZapret",
  }),
  install_component: async (a) => {
    const component = String(a.component);
    await simulateInstall(component);
    if (component === "zapret2") state.settings.zapret2Version = ZAPRET2_PIN;
    else if (component === "zapret") state.zapretInstalled = true;
    else state.tgInstalled = true;
    emit("install-progress", { component, phase: "done", downloaded: 0, total: 0 });
    return component === "zapret" ? LEGACY_PIN : ZAPRET2_PIN;
  },
  set_zapret_engine: async (a) => {
    const engine = a.engine === "zapret1" ? "zapret1" : "zapret2";
    // A missing tree is downloaded first, like the backend does.
    if (engine === "zapret2" && state.settings.zapret2Version == null) {
      await simulateInstall("zapret2");
      state.settings.zapret2Version = ZAPRET2_PIN;
    }
    if (engine === "zapret1" && !state.zapretInstalled) {
      await simulateInstall("zapret");
      state.zapretInstalled = true;
    }
    await sleep(600);
    state.settings.engine = engine;
    if (engine === "zapret2" && !state.settings.zapret2MigrationDone) {
      state.settings.zapret2MigrationDone = true;
      state.settings.migratedFromZapret1 = true;
      state.migration = { phase: "done", error: null };
    }
    // A running bypass comes back on the new engine.
    return {
      engine,
      installed: true,
      serviceReinstalled: false,
      restarted: state.zapretRunning,
      restartError: null,
      settings: { ...state.settings },
    };
  },
  get_engine_migration: () => {
    // The backend starts the migration by itself on boot.
    if (state.migration.phase === "pending") void runMigration().catch(() => {});
    return { ...state.migration };
  },
  retry_engine_migration: async () => {
    await runMigration();
    return { ...state.settings };
  },
  complete_onboarding: () => {
    state.settings.onboardingV2Seen = true;
    state.settings.lastSeenChangelogVersion = APP_VERSION;
    return { ...state.settings };
  },
  list_strategies: () => STRATEGIES,
  get_status: () => ({
    zapret: {
      running: state.zapretRunning,
      currentStrategy: state.zapretRunning
        ? state.settings.engine === "zapret2"
          ? state.settings.selectedStrategyZapret2
          : state.settings.selectedStrategy
        : null,
      engine: state.settings.engine,
      launchSource: state.zapretRunning ? "manual" : null,
      launchPid: state.zapretRunning ? 4242 : null,
      conflicts: [],
      serviceInstalled: false,
      serviceState: null,
      serviceStrategy: null,
      windivertState: state.zapretRunning ? "RUNNING" : null,
      windivertSysPresent: true,
    },
    tg: {
      installed: true,
      running: state.tgRunning,
      host: "127.0.0.1",
      port: 1443,
      secret: "dd3f9c1a7be04d52a86c10f4e9d7b2a5c1",
      tgLink: "tg://proxy?server=127.0.0.1&port=1443&secret=dd3f9c1a7be04d52a86c10f4e9d7b2a5c1",
      shareLink: "https://t.me/proxy?server=127.0.0.1&port=1443&secret=dd3f9c1a7be04d52a86c10f4e9d7b2a5c1",
    },
    warp: {
      installed: true,
      connected: state.warpConnected,
      mode: state.warpMode,
      registered: true,
      detail: null,
    },
    autopilot: handlers.get_autopilot_status({}),
    testsRunning: state.testsRunning,
  }),
  get_autopilot_status: () => ({
    enabled: state.autopilotEnabled,
    checking: false,
    switching: false,
    lastCheckAt: "2026-11-08 12:30:17",
    lastHealthPercent: 92,
    lastMessage: "YouTube: 5 из 6 адресов отвечают, Discord и Cloudflare в порядке.",
    policy: "stability",
    switchMode: "rotate_policy",
    switchesThisHour: 1,
    services: [
      serviceHealth("discord", 5, 5, 84),
      serviceHealth("youtube", 5, 6, 132, ["i.ytimg.com"]),
      serviceHealth("telegram", 3, 3, 71),
      serviceHealth("cloudflare", 3, 3, 49),
    ],
    internetOk: true,
    nextCheckAt: "12:45",
    monitoringOnly: false,
    history: [
      { at: "12:30:17", kind: "recovered", message: "YouTube снова отвечает на повторной проверке — стратегия не менялась." },
      { at: "12:30:02", kind: "flaky", message: "YouTube: 2 из 6 адресов. Жду 15 секунд и проверю ещё раз." },
      { at: "12:15:01", kind: "check_ok", message: "Всё в порядке: Discord 5/5, YouTube 6/6, Cloudflare 3/3." },
      { at: "11:42:10", kind: "switch", message: "Discord не отвечал на двух проверках. Сменил general (ALT3) → general (ALT5), проверка прошла." },
      { at: "11:41:55", kind: "degraded", message: "Discord: 0 из 5 адресов, доступность 45%." },
    ],
  }),
  run_autopilot_check_now: () => handlers.get_autopilot_status({}),
  start_zapret: () => {
    state.zapretRunning = true;
  },
  stop_zapret: () => {
    state.zapretRunning = false;
  },
  zapret_status: () => ({}),
  get_service_settings: () => ({
    gameFilterMode: "off",
    ipsetMode: "loaded",
    autoUpdateCheck: false,
    youtubeWsMode: state.youtubeWsMode,
    // Only the new engine's strategies have the setting.
    youtubeWsSupported: state.settings.engine === "zapret2",
  }),
  set_youtube_ws: (a) => {
    state.youtubeWsMode = String(a.mode);
  },
  get_active_fakes: () => ({
    files: ["quic_initial_www_google_com.bin", "stun.bin", "tls_clienthello_www_google_com.bin"],
    discordCurrent: "stun.bin",
    gameCurrent: "quic_initial_www_google_com.bin",
  }),
  check_hosts_file: () => ({ upToDate: true, tempFile: "", hostsFile: "" }),
  open_hosts_folder: () => undefined,
  run_diagnostics: () => [
    { id: "bfe", status: "ok", detail: "" },
    { id: "proxy", status: "ok", detail: "" },
    { id: "tcp_timestamps", status: "warn", detail: "TCP timestamps выключены — включаю через netsh." },
    { id: "adguard", status: "ok", detail: "" },
    { id: "vpn", status: "fail", detail: "Найдены службы: WireGuardTunnel$office" },
    { id: "secure_dns", status: "ok", detail: "Cloudflare (DoH)" },
    { id: "conflicting_bypasses", status: "ok", detail: "" },
  ],
  clear_discord_cache: () => ["Discord", "Discord Canary"],
  check_services: (a) =>
    (a.ids as string[]).map((id) =>
      id === "telegram"
        ? { ...serviceHealth(id, 2, 3, 96, ["web.telegram.org"]), state: "partial" }
        : serviceHealth(id, id === "youtube" ? 6 : 5, id === "youtube" ? 6 : 5, 60 + id.length * 7),
    ),
  tg_status: () => (handlers.get_status({}) as { tg: unknown }).tg,
  start_tg: () => {
    state.tgRunning = true;
  },
  stop_tg: () => {
    state.tgRunning = false;
  },
  warp_details: () => ({
    installed: true,
    connected: state.warpConnected,
    mode: state.warpMode,
    registered: true,
    detail: null,
  }),
  warp_connect: () => {
    state.warpConnected = true;
  },
  warp_disconnect: () => {
    state.warpConnected = false;
  },
  warp_set_mode: (a) => {
    state.warpMode = a.mode as string;
    return state.warpMode;
  },
  warp_reset_keys: () => {
    const wasConnected = state.warpConnected;
    const reconnected = wasConnected && state.zapretRunning;
    state.warpConnected = reconnected;
    return { wasConnected, reconnected, needsZapret: wasConnected && !reconnected };
  },
  list_conflict_apps: () => ["ExitLag"],
  kill_conflict_apps: () => ["ExitLag"],
  warp_conflict_apps: () => ["ExitLag"],
  // The legacy engine is frozen on its pin and never appears here.
  check_updates: () => [
    {
      component: "zapret2",
      installed: state.settings.zapret2Version,
      latest: ZAPRET2_PIN,
      updateAvailable: false,
      releaseUrl: null,
      error: null,
    },
    { component: "tgproxy", installed: "1.4.2", latest: "1.4.2", updateAvailable: false, releaseUrl: null, error: null },
  ],
  check_app_update: () => {
    // Open the preview with ?update to see the "update available" state.
    const available = new URLSearchParams(window.location.search).has("update");
    return {
      current: "0.6.0",
      latest: available ? "0.6.1" : "0.6.0",
      updateAvailable: available,
      releaseUrl: null,
      error: null,
    };
  },
  get_autostart_state: () => ({ launchAtLogin: true, loginEntryPresent: true }),
  read_user_lists: () => ({
    files: [
      { name: "list-general-user.txt", content: "example.org\nsubdomain.example.com\n", exists: true },
      { name: "list-exclude-user.txt", content: "", exists: false },
      { name: "ipset-exclude-user.txt", content: "203.0.113.0/24\n", exists: true },
    ],
  }),
  read_log: (a) => logText(String(a.name)),
  logs_dir_path: () => "C:\\EasyZapret\\logs",
  get_log_report: () =>
    "# EasyZapret report\n\n- Version: 0.6.0\n- System: Windows 11 (26100)\n- Admin: yes\n\n## Logs: app\n\n```\n" +
    logText("app") +
    "\n```\n",
  save_log_report: () => "C:\\EasyZapret\\logs\\easyzapret-report-20261108-123000.md",
};

const listeners = new Map<string, Set<number>>();
const callbacks = new Map<number, (event: unknown) => void>();
let nextCallbackId = 1;

function emit(event: string, payload: unknown) {
  listeners.get(event)?.forEach((id) => callbacks.get(id)?.({ event, id, payload }));
}

function simulateServiceTests(configs: string[], services: string[]) {
  state.testsRunning = true;
  emit("test-event", {
    kind: "started",
    mode: "service",
    configs,
    services,
    targetsPerConfig: services.length * 3,
  });
  let delay = 300;
  configs.forEach((config, index) => {
    window.setTimeout(() => emit("test-event", { kind: "config-start", config, index, total: configs.length }), delay);
    services.forEach((group) => {
      for (let n = 0; n < 3; n += 1) {
        delay += 160;
        const ok = (index + group.length + n) % 5 !== 0;
        window.setTimeout(
          () =>
            emit("test-event", {
              kind: "target-result",
              result: {
                config,
                group,
                name: `${group}-${n + 1}.example`,
                status: ok ? "ok" : "fail",
                detail: ok ? "HTTP 200 · 84 ms" : "timeout after 5000 ms",
              },
            }),
          delay,
        );
      }
    });
    delay += 200;
    window.setTimeout(() => emit("test-event", { kind: "config-done", config, ok: 0, fail: 0 }), delay);
  });
  window.setTimeout(() => {
    state.testsRunning = false;
    emit("test-event", { kind: "finished", best: configs[0] ?? null, summary: [] });
  }, delay + 300);
}

export function installDevMock() {
  const win = window as MockWindow;
  if (win.__TAURI_INTERNALS__) return;

  Object.assign(win, {
    __TAURI_EVENT_PLUGIN_INTERNALS__: {
      unregisterListener: (event: string, id: number) => listeners.get(event)?.delete(id),
    },
  });

  win.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
    transformCallback: (callback: (event: unknown) => void) => {
      const id = nextCallbackId++;
      callbacks.set(id, callback);
      return id;
    },
    unregisterCallback: (id: number) => callbacks.delete(id),
    invoke: async (command: string, args: Record<string, unknown> = {}) => {
      if (command === "plugin:event|listen") {
        const event = String(args.event);
        const id = Number(args.handler);
        if (!listeners.has(event)) listeners.set(event, new Set());
        listeners.get(event)!.add(id);
        return id;
      }
      if (command.startsWith("plugin:")) {
        if (command === "plugin:window|is_maximized") return false;
        return null;
      }
      if (command === "run_tests") {
        simulateServiceTests(args.configs as string[], (args.services as string[]) ?? []);
        return null;
      }
      const handler = handlers[command];
      if (!handler) return null;
      return handler(args);
    },
  };
}
