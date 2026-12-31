import type { TFunction } from "i18next";

const KNOWN_ERRORS = [
  "windivert_busy",
  "already_running",
  "service_running",
  "not_installed",
  "no_backup",
  "tests_already_running",
  "service_installed",
  "dpi_suite_unavailable",
  "zapret_required",
  "warp_not_installed",
  "autopilot_busy",
  "no_services",
  "no_configs",
  "unknown_engine",
  "zapret1_not_installed",
  "zapret2_not_installed",
  "engine_migration_running",
  "zapret_tests_running",
  "files_busy",
];

export function errText(t: TFunction, e: unknown): string {
  const msg = String(e);
  if (KNOWN_ERRORS.includes(msg)) return t(`errors.${msg}`);
  if (msg.toLowerCase().includes("network")) return t("errors.network");
  return t("errors.generic", { message: msg });
}

/**
 * The reason alone, for a place that already says what failed: a known code
 * is translated, anything else is shown as the backend reported it.
 */
export function errDetail(t: TFunction, e: unknown): string {
  const msg = String(e);
  if (KNOWN_ERRORS.includes(msg)) return t(`errors.${msg}`);
  if (msg.toLowerCase().includes("network")) return t("errors.network");
  return msg;
}
