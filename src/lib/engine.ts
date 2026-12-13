import type { TFunction } from "i18next";
import type { ComponentId, ComponentsState, ZapretEngine } from "./types";

/** The legacy engine is frozen on this FlowSeal release. */
export const LEGACY_VERSION = "1.10.4";

/** Component that holds the files of an engine. */
export function engineComponent(engine: ZapretEngine): "zapret" | "zapret2" {
  switch (engine) {
    case "zapret1":
      return "zapret";
    case "zapret2":
      return "zapret2";
    default: {
      const _exhaustive: never = engine;
      return _exhaustive;
    }
  }
}

export function engineInstalled(
  components: ComponentsState | null,
  engine: ZapretEngine,
): boolean {
  if (!components) return false;
  switch (engine) {
    case "zapret1":
      return components.zapretInstalled;
    case "zapret2":
      return components.zapret2Installed;
    default: {
      const _exhaustive: never = engine;
      return _exhaustive;
    }
  }
}

/** Name shown to the user. The main engine is plain "Zapret" everywhere. */
export function componentLabel(t: TFunction, component: ComponentId): string {
  switch (component) {
    case "zapret2":
      return t("engine.mainName");
    case "zapret":
      return t("engine.legacyName");
    case "tgproxy":
      return "Telegram Proxy";
    default: {
      const _exhaustive: never = component;
      return _exhaustive;
    }
  }
}
