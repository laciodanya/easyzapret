import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { LEGACY_VERSION } from "../lib/engine";
import { errDetail, errText } from "../lib/errors";
import { engineControlsBusy, useStore } from "../lib/store";
import { toast } from "../lib/toast";
import type { ZapretEngine } from "../lib/types";
import { ConfirmModal, cn } from "./ui";

/**
 * Title-bar control that turns the legacy engine (zapret1, pinned 1.10.4) on
 * and off. Off is the normal state: the main engine is active.
 */
export function LegacySwitch() {
  const { t } = useTranslation();
  const settings = useStore((s) => s.settings);
  const components = useStore((s) => s.components);
  const busy = useStore(engineControlsBusy);
  const switching = useStore((s) => s.engineSwitching);
  const switchEngine = useStore((s) => s.switchEngine);
  const [target, setTarget] = useState<ZapretEngine | null>(null);
  // Keeps the dialog text in place while it animates out after `target` clears.
  const shownTarget = useRef<ZapretEngine>("zapret1");
  if (target) shownTarget.current = target;

  // The title bar is drawn before settings arrive; the control waits for them.
  if (!settings) return null;

  const legacy = settings.engine === "zapret1";
  const toLegacy = shownTarget.current === "zapret1";

  async function confirm() {
    if (!target) return;
    try {
      const result = await switchEngine(target);
      setTarget(null);
      toast(
        result.engine === "zapret1"
          ? t("engine.switchedToLegacy", { version: LEGACY_VERSION })
          : t("engine.switchedToMain"),
        "ok",
      );
      if (result.restartError) {
        toast(t("engine.restartFailed", { message: errDetail(t, result.restartError) }), "fail");
      }
    } catch (e) {
      toast(errText(t, e), "fail");
    }
  }

  const hint = busy
    ? t("engine.switchBusy")
    : legacy
      ? t("engine.legacySwitchOn")
      : t("engine.legacySwitchOff", { version: LEGACY_VERSION });

  const lines = toLegacy
    ? [
        t("engine.confirmLegacyBody1", { version: LEGACY_VERSION }),
        t("engine.confirmSwitchBody"),
        t("engine.confirmLegacyBody2"),
        !components?.zapretInstalled &&
          t("engine.confirmLegacyDownload", { version: LEGACY_VERSION }),
      ]
    : [
        t("engine.confirmSwitchBody"),
        t("engine.confirmMainBody"),
        !components?.zapret2Installed && t("engine.confirmMainDownload"),
      ];

  return (
    <>
      <button
        type="button"
        role="switch"
        aria-checked={legacy}
        data-tour="legacy-switch"
        title={hint}
        disabled={busy}
        onClick={() => setTarget(legacy ? "zapret2" : "zapret1")}
        className={cn(
          "flex h-full items-center gap-2 px-3 text-xs font-medium transition-colors hover:bg-raised disabled:pointer-events-none disabled:opacity-45",
          legacy ? "text-fg" : "text-muted hover:text-fg",
        )}
      >
        <span>{t("engine.legacySwitch")}</span>
        <span
          aria-hidden
          className={cn(
            "relative inline-flex h-4 w-7 shrink-0 items-center rounded-full transition-colors duration-300",
            legacy ? "bg-warn" : "bg-line-strong",
          )}
        >
          <span
            className={cn(
              "absolute left-0.5 h-3 w-3 rounded-full bg-white shadow-sm transition-transform duration-300",
              legacy ? "translate-x-3" : "translate-x-0",
            )}
          />
        </span>
      </button>

      <ConfirmModal
        open={target !== null}
        title={toLegacy ? t("engine.confirmLegacyTitle") : t("engine.confirmMainTitle")}
        confirmLabel={toLegacy ? t("engine.confirmLegacyAction") : t("engine.confirmMainAction")}
        tone="primary"
        busy={switching}
        onClose={() => {
          if (!switching) setTarget(null);
        }}
        onConfirm={() => void confirm()}
      >
        <div className="space-y-3">
          {lines
            .filter((line): line is string => typeof line === "string")
            .map((line) => (
              <p key={line}>{line}</p>
            ))}
        </div>
      </ConfirmModal>
    </>
  );
}
