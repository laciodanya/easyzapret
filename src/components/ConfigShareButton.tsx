import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import i18n, { systemLanguage } from "../i18n";
import { api } from "../lib/api";
import { copyText, readClipboardText } from "../lib/clipboard";
import { errText } from "../lib/errors";
import { usePresence } from "../lib/presence";
import { applyTheme, useStore } from "../lib/store";
import { toast } from "../lib/toast";
import { Icon } from "./icons";
import { Button, Input, Spinner, cn } from "./ui";

/** Title-bar control: short EZ-… config key copy / paste in a compact popover. */
export function ConfigShareButton() {
  const { t } = useTranslation();
  const refreshComponents = useStore((s) => s.refreshComponents);
  const refreshStrategies = useStore((s) => s.refreshStrategies);

  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState<"copy" | "import" | null>(null);
  const [draft, setDraft] = useState("");
  const [lastKey, setLastKey] = useState<string | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const presence = usePresence(open, 140);

  useEffect(() => {
    if (!open) return;
    const onPointer = (e: PointerEvent) => {
      if (root.current && !root.current.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("pointerdown", onPointer);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("pointerdown", onPointer);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  async function openPanel() {
    if (open) {
      setOpen(false);
      return;
    }
    const clip = (await readClipboardText())?.trim() ?? "";
    const looksLikeKey =
      /^(EZ-|ez-|EZ|ez)[A-Za-z0-9_-]{4,22}$/.test(clip) && clip.length <= 25 && !clip.includes("{");
    setDraft(looksLikeKey ? clip : lastKey ?? "");
    setOpen(true);
  }

  async function onCopy() {
    setBusy("copy");
    try {
      const key = await api.exportSettingsKey();
      setLastKey(key);
      setDraft(key);
      const ok = await copyText(key);
      toast(ok ? t("settings.shareKeyCopied") : key, ok ? "ok" : "info");
    } catch (e) {
      toast(errText(t, e), "fail");
    } finally {
      setBusy(null);
    }
  }

  async function onApply() {
    const key = draft.trim();
    if (!key) {
      toast(t("settings.shareKeyEmpty"), "fail");
      return;
    }
    setBusy("import");
    try {
      const result = await api.importSettings(key);
      const lang = result.settings.language ?? systemLanguage();
      if (i18n.language !== lang) await i18n.changeLanguage(lang);
      applyTheme(result.settings.theme);
      useStore.setState({ settings: result.settings });
      await Promise.all([refreshComponents(), refreshStrategies()]);
      setOpen(false);
      if (result.warnings.length > 0) {
        toast(
          t("settings.importDoneWithWarnings", {
            lists: result.listsWritten,
            warnings: result.warnings.length,
          }),
          "info",
        );
      } else {
        toast(t("settings.importDone", { lists: result.listsWritten }), "ok");
      }
    } catch (e) {
      toast(errText(t, e), "fail");
    } finally {
      setBusy(null);
    }
  }

  const label = t("settings.shareKey");

  return (
    <div ref={root} className="h-full">
      <button
        type="button"
        aria-label={label}
        title={label}
        aria-expanded={open}
        onClick={() => void openPanel()}
        className={cn(
          "relative flex h-full w-11 items-center justify-center transition-colors hover:bg-raised",
          open ? "text-fg bg-raised/60" : "text-muted hover:text-fg",
        )}
      >
        <Icon name="key" size={15} strokeWidth={1.6} />
      </button>

      {presence.mounted && (
        <div
          role="dialog"
          aria-label={label}
          data-state={presence.state}
          className={cn(
            "ez-drop fixed right-14 top-[42px] z-40 w-[22rem] origin-top-right rounded-panel border border-line-strong bg-lift p-4 text-[13px] shadow-[var(--shadow-modal)]",
            presence.state === "closed" && "pointer-events-none",
          )}
        >
          <div className="text-sm font-semibold">{t("settings.shareKey")}</div>
          <p className="mt-1.5 text-xs leading-snug text-muted">{t("settings.shareKeyHint")}</p>

          <div className="mt-3 flex gap-2">
            <Button
              size="sm"
              variant="primary"
              className="flex-1"
              disabled={busy !== null}
              onClick={() => void onCopy()}
            >
              {busy === "copy" ? <Spinner size={14} /> : <Icon name="copy" size={14} />}
              {t("settings.shareKeyCopy")}
            </Button>
          </div>

          <div className="mt-3 space-y-2">
            <Input
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              placeholder={t("settings.shareKeyModalPlaceholder")}
              className="font-mono text-xs tracking-wide"
              disabled={busy !== null}
              onKeyDown={(e) => {
                if (e.key === "Enter") void onApply();
              }}
            />
            <div className="flex justify-end gap-2">
              <Button size="sm" variant="ghost" disabled={busy !== null} onClick={() => setOpen(false)}>
                {t("common.cancel")}
              </Button>
              <Button
                size="sm"
                variant="primary"
                disabled={busy !== null || !draft.trim()}
                onClick={() => void onApply()}
              >
                {busy === "import" && <Spinner size={14} />}
                {t("settings.shareKeyApply")}
              </Button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
