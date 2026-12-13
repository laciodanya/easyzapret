export interface AppInfo {
  version: string;
  dataDir: string;
  isAdmin: boolean;
  isWindows: boolean;
}

export interface AutopilotSettings {
  enabled: boolean;
  intervalMinutes: number;
  policy: "stability" | "speed" | "gaming";
  switchMode: "rotate_policy" | "rotate_custom" | "best_by_tests";
  allowedStrategies: string[];
  maxTestStrategies: number;
  autoSwitchStrategy: boolean;
  minHealthPercent: number;
  probeDiscord: boolean;
  probeYoutube: boolean;
  probeCloudflare: boolean;
  probeGoogle: boolean;
  probeTelegram: boolean;
  deepCheck: boolean;
  autoEnableWarp: boolean;
  notifyOnSwitch: boolean;
  notifyOnDegraded: boolean;
  maxSwitchesPerHour: number;
  onlyWhenZapretRunning: boolean;
}

export interface AutostartSettings {
  launchAtLogin: boolean;
  autoStartZapret: boolean;
  autoStartWarp: boolean;
  autoStartTg: boolean;
  startMinimized: boolean;
}

export interface AutostartState {
  launchAtLogin: boolean;
  loginEntryPresent: boolean;
}

/** `zapret2` is the main engine, `zapret1` the legacy fallback pinned to 1.10.4. */
export type ZapretEngine = "zapret1" | "zapret2";

/** Installable components. `zapret` is the legacy zapret1 tree. */
export type ComponentId = "zapret" | "zapret2" | "tgproxy";

export interface Settings {
  language: "ru" | "en" | null;
  theme: "light" | "dark" | "system";
  engine: ZapretEngine;
  /** Strategy of the legacy zapret1 tree. */
  selectedStrategy: string | null;
  selectedStrategyZapret2: string | null;
  zapretVersion: string | null;
  zapret2Version: string | null;
  tgVersion: string | null;
  checkUpdatesOnStart: boolean;
  autopilot: AutopilotSettings;
  autostart: AutostartSettings;
  lastSeenChangelogVersion: string | null;
  /** The one-time forced move to zapret2 has finished. */
  zapret2MigrationDone: boolean;
  /** That move took this install off zapret1. */
  migratedFromZapret1: boolean;
  /** The mandatory tour about the new engine was completed. */
  onboardingV2Seen: boolean;
}

export type MigrationPhase = "pending" | "running" | "done" | "failed";

export interface EngineMigrationStatus {
  phase: MigrationPhase;
  error: string | null;
}

/** Result of importing a shareable EasyZapret config JSON. */
export interface ConfigImportResult {
  settings: Settings;
  listsWritten: number;
  serviceApplied: boolean;
  warnings: string[];
}

export type ServiceId = "discord" | "youtube" | "telegram" | "cloudflare" | "games" | "google";

export interface ServiceHealth {
  id: ServiceId;
  ok: number;
  total: number;
  avgMs: number | null;
  bulkBlocked: boolean;
  failed: string[];
  state: "ok" | "partial" | "down";
}

export type AutopilotHistoryKind =
  | "check_ok"
  | "degraded"
  | "flaky"
  | "offline"
  | "switch"
  | "recovered"
  | "failed"
  | "skipped"
  | "info";

export interface AutopilotHistoryEntry {
  at: string;
  kind: AutopilotHistoryKind;
  message: string;
}

export interface AutopilotStatus {
  enabled: boolean;
  checking: boolean;
  switching: boolean;
  lastCheckAt: string | null;
  lastHealthPercent: number | null;
  lastMessage: string | null;
  policy: string;
  switchMode: string;
  switchesThisHour: number;
  services: ServiceHealth[];
  internetOk: boolean | null;
  nextCheckAt: string | null;
  history: AutopilotHistoryEntry[];
  monitoringOnly: boolean;
}

export interface AutopilotEvent {
  kind: string;
  message: string;
  fromStrategy: string | null;
  toStrategy: string | null;
  healthPercent: number | null;
}

export interface ComponentsState {
  zapretInstalled: boolean;
  zapretVersion: string | null;
  zapret2Installed: boolean;
  zapret2Version: string | null;
  tgInstalled: boolean;
  tgVersion: string | null;
  dataDir: string;
}

export interface EngineSwitchResult {
  engine: ZapretEngine;
  installed: boolean;
  serviceReinstalled: boolean;
  /** A strategy that ran as a plain process is running again on the new engine. */
  restarted: boolean;
  /** Why that restart did not happen; the switch itself still succeeded. */
  restartError: string | null;
  settings: Settings;
}

export interface ZapretConflict {
  pid: number;
  path: string;
}

export interface ZapretStatus {
  running: boolean;
  currentStrategy: string | null;
  engine: ZapretEngine;
  launchSource: "manual" | "service" | "process" | null;
  launchPid: number | null;
  conflicts: ZapretConflict[];
  serviceInstalled: boolean;
  serviceState: string | null;
  serviceStrategy: string | null;
  windivertState: string | null;
  windivertSysPresent: boolean;
}

export interface TgStatus {
  installed: boolean;
  running: boolean;
  host: string;
  port: number;
  secret: string | null;
  tgLink: string | null;
  shareLink: string | null;
}

export interface WarpStatus {
  installed: boolean;
  connected: boolean;
  mode: string | null;
  registered: boolean;
  detail: string | null;
}

export interface WarpResetResult {
  wasConnected: boolean;
  reconnected: boolean;
  /** WARP was connected, but Zapret is off, so it stayed disconnected. */
  needsZapret: boolean;
}

export interface FullStatus {
  zapret: ZapretStatus;
  tg: TgStatus;
  warp: WarpStatus;
  autopilot: AutopilotStatus;
  testsRunning: boolean;
}

/** How the googlevideo.com profile of FlowSeal 2.0.0+ strategies works. */
export type YoutubeWsMode = "disabled" | "ws-fake" | "ws-disorder" | "ws-disorder2";

export interface ServiceSettings {
  gameFilterMode: "off" | "all" | "tcp" | "udp";
  ipsetMode: "none" | "loaded" | "any";
  autoUpdateCheck: boolean;
  youtubeWsMode: YoutubeWsMode;
  /** The active engine's strategies take a YouTube WS mode. */
  youtubeWsSupported: boolean;
}

export interface ActiveFakesStatus {
  files: string[];
  discordCurrent: string | null;
  gameCurrent: string | null;
}

/** The update check never reports the legacy tree: it is frozen on its pin. */
export type UpdatableComponent = Exclude<ComponentId, "zapret">;

export interface UpdateStatus {
  component: UpdatableComponent;
  installed: string | null;
  latest: string | null;
  updateAvailable: boolean;
  releaseUrl: string | null;
  error: string | null;
}

export interface DataUpdateStatus {
  component: "ipset" | "hosts";
  updateAvailable: boolean;
  latestHash: string | null;
  error: string | null;
}

export interface AppUpdateStatus {
  current: string;
  latest: string | null;
  updateAvailable: boolean;
  releaseUrl: string | null;
  error: string | null;
}

export interface DiagItem {
  id: string;
  status: "ok" | "warn" | "fail";
  detail: string;
}

export interface HostsCheck {
  upToDate: boolean;
  tempFile: string;
  hostsFile: string;
}

export interface UserListFile {
  name: string;
  content: string;
  exists: boolean;
}

export interface InstallProgress {
  component: string;
  phase: "downloading" | "extracting" | "done" | "error";
  downloaded: number;
  total: number;
}

export interface TestTargetResult {
  config: string;
  name: string;
  status: "ok" | "warn" | "fail" | "timeout" | "skipped";
  detail: string;
  group?: string | null;
}

export type TestMode = "service" | "standard" | "dpi";

export interface GroupCount {
  ok: number;
  total: number;
}

export type TestEvent =
  | { kind: "started"; mode: string; configs: string[]; services?: string[]; targetsPerConfig: number }
  | { kind: "config-start"; config: string; index: number; total: number }
  | { kind: "target-result"; result: TestTargetResult }
  | {
      kind: "config-done";
      config: string;
      ok: number;
      fail: number;
      error?: string;
      groups?: Record<string, GroupCount>;
    }
  | { kind: "finished"; best: string | null; summary: { config: string; ok: number; fail: number }[] }
  | { kind: "cancelled" }
  | { kind: "error"; message: string };
