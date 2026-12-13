import { useEffect, useId, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { LEGACY_VERSION } from "../lib/engine";
import { errDetail } from "../lib/errors";
import { migrationScreen, useStore } from "../lib/store";
import type { InstallProgress } from "../lib/types";
import { Logo } from "./Logo";
import { Button, ProgressBar } from "./ui";

/**
 * Blocking screen for the one-time move to the new engine: progress while the
 * backend downloads and switches, and the reason plus a retry when it failed.
 * A failure never leaves the user silently on the legacy engine.
 */
export function EngineMigrationScreen() {
  const { t } = useTranslation();
  const screen = useStore(migrationScreen);
  const error = useStore((s) => s.migration?.error ?? null);
  const retryMigration = useStore((s) => s.retryMigration);
  const dismissMigrationError = useStore((s) => s.dismissMigrationError);
  const [progress, setProgress] = useState<InstallProgress | null>(null);
  const titleId = useId();

  useEffect(() => {
    if (screen !== "running") {
      setProgress(null);
      return;
    }
    let unlisten: UnlistenFn | null = null;
    let cancelled = false;
    listen<InstallProgress>("install-progress", (e) => {
      if (e.payload.component === "zapret2") setProgress(e.payload);
    }).then((fn) => {
      if (cancelled) fn();
      else unlisten = fn;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [screen]);

  if (!screen) return null;

  const downloading = progress?.phase === "downloading" && progress.total > 0;
  const percent = downloading
    ? Math.round((progress.downloaded / progress.total) * 100)
    : undefined;
  const stage = downloading
    ? t("setup.downloading", { percent })
    : progress?.phase === "extracting"
      ? t("setup.extracting")
      : t("migration.switching");

  return createPortal(
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby={titleId}
      className="fixed inset-0 z-[80] flex items-center justify-center p-6"
    >
      <div className="ez-scrim absolute inset-0 bg-[var(--scrim)]" data-state="open" />
      {/* The window can still be dragged by its title bar. */}
      <div data-tauri-drag-region className="absolute inset-x-0 top-0 h-9" />

      <div
        data-state="open"
        className="ez-modal relative w-full max-w-[460px] rounded-modal border border-line bg-panel px-9 pb-8 pt-9 shadow-[var(--shadow-modal)]"
      >
        <Logo size={40} />
        {screen === "running" ? (
          <>
            <h2
              id={titleId}
              className="mt-6 text-[26px] font-semibold leading-[1.15] tracking-[-0.015em] text-fg"
            >
              {t("migration.runningTitle")}
            </h2>
            <p className="mt-3 text-[15px] leading-relaxed text-muted">
              {t("migration.runningBody")}
            </p>
            <div className="mt-7">
              <ProgressBar value={percent} />
              <div className="mt-2.5 text-[13px] text-muted" aria-live="polite">
                {stage}
              </div>
            </div>
          </>
        ) : (
          <>
            <h2
              id={titleId}
              className="mt-6 text-[26px] font-semibold leading-[1.15] tracking-[-0.015em] text-fg"
            >
              {t("migration.failedTitle")}
            </h2>
            <p className="mt-3 text-[15px] leading-relaxed text-muted">
              {t("migration.failedBody", { version: LEGACY_VERSION })}
            </p>
            {error && (
              <div className="selectable mt-5 max-h-28 overflow-y-auto rounded-control border border-fail/30 bg-fail-soft px-3.5 py-2.5 text-[13px] leading-snug text-fg">
                {errDetail(t, error)}
              </div>
            )}
            <p className="mt-4 text-[13px] leading-snug text-faint">{t("migration.retryHint")}</p>
            <div className="mt-7 flex justify-end gap-2">
              <Button variant="ghost" onClick={dismissMigrationError}>
                {t("migration.stayOnLegacy")}
              </Button>
              <Button variant="primary" autoFocus onClick={() => void retryMigration()}>
                {t("migration.retry")}
              </Button>
            </div>
          </>
        )}
      </div>
    </div>,
    document.body,
  );
}
