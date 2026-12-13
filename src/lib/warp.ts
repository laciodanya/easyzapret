import type { TFunction } from "i18next";
import { api } from "./api";
import { errText } from "./errors";
import { getStatus, waitForStatus } from "./status";
import { useStore } from "./store";
import type { FullStatus, Settings } from "./types";

/** How long the UI waits for `warp-cli` to report the requested state. */
const WARP_WAIT_MS = 40_000;

export type WarpSwitchOutcome =
  | { kind: "done" }
  | { kind: "notInstalled" }
  | { kind: "needZapret" }
  | { kind: "timeout" }
  | { kind: "failed"; error: unknown };

/**
 * WARP may only be connected while Zapret runs on the active engine. This is
 * the one gate both the home tile and the WARP page use; the backend enforces
 * the same rule in `warp_connect`.
 */
export function zapretGateOpen(status: FullStatus | null, settings: Settings | null): boolean {
  return !!status?.zapret.running && !!settings && status.zapret.engine === settings.engine;
}

/** Connects or disconnects WARP and waits until the client reports it. */
export async function switchWarp(connect: boolean): Promise<WarpSwitchOutcome> {
  if (connect) {
    let { status } = useStore.getState();
    if (!status?.warp.installed) return { kind: "notInstalled" };
    if (!zapretGateOpen(status, useStore.getState().settings)) {
      // The polled status can be a few seconds old, e.g. right after Zapret
      // was started or the engine was switched. Ask again before refusing.
      status = await getStatus().catch(() => status);
      if (status) useStore.setState({ status });
      if (!zapretGateOpen(status, useStore.getState().settings)) return { kind: "needZapret" };
    }
  }
  try {
    if (connect) await api.warpConnect();
    else await api.warpDisconnect();
  } catch (error) {
    const code = String(error);
    if (code === "zapret_required") return { kind: "needZapret" };
    if (code === "warp_not_installed") return { kind: "notInstalled" };
    return { kind: "failed", error };
  }
  const reached = await waitForStatus(
    (next) => next.warp.connected === connect,
    (next) => useStore.setState({ status: next }),
    WARP_WAIT_MS,
  );
  return reached ? { kind: "done" } : { kind: "timeout" };
}

/** What to tell the user about an outcome; `null` when it simply worked. */
export function warpOutcomeMessage(
  t: TFunction,
  connect: boolean,
  outcome: WarpSwitchOutcome,
): string | null {
  switch (outcome.kind) {
    case "done":
      return null;
    case "notInstalled":
      return t("errors.warp_not_installed");
    case "needZapret":
      return t("warp.needZapret");
    case "timeout":
      return t(connect ? "warp.connectTimeout" : "warp.disconnectTimeout");
    case "failed":
      return errText(t, outcome.error);
    default: {
      const _exhaustive: never = outcome;
      return _exhaustive;
    }
  }
}
