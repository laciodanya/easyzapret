import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { LEGACY_VERSION } from "../lib/engine";
import { errText } from "../lib/errors";
import { tourDue, useStore } from "../lib/store";
import { toast } from "../lib/toast";
import { Icon } from "./icons";
import { Badge, Button, Spinner, cn } from "./ui";

/** Steps in the order they are shown. `legacy` points at the title-bar switch. */
const STEPS = ["engine", "lua", "moved", "legacy", "updates", "rest"] as const;
type StepId = (typeof STEPS)[number];

/** `data-tour` name of the control a step puts the spotlight on. */
const ANCHORS: Partial<Record<StepId, string>> = { legacy: "legacy-switch" };

const CARD_GAP = 18;
const EDGE = 16;
const TITLE_BAR = 36;

interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

interface Layout {
  card: { left: number; top: number };
  /** Hole in the dim. Zero-sized when the step has no anchor. */
  spot: Box;
  /** Distance from the card's left edge to the pointer, when anchored. */
  pointer: number | null;
}

function anchorBox(name: string): Box | null {
  const el = document.querySelector(`[data-tour="${name}"]`);
  if (!(el instanceof HTMLElement)) return null;
  const rect = el.getBoundingClientRect();
  if (rect.width < 2 || rect.height < 2) return null;
  // The title-bar control is as tall as the bar; keep the ring inside it.
  return { left: rect.left, top: rect.top + 4, width: rect.width, height: rect.height - 8 };
}

function computeLayout(card: HTMLElement, anchor: string | undefined): Layout {
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  const width = card.offsetWidth;
  const height = card.offsetHeight;
  const spot = anchor ? anchorBox(anchor) : null;

  if (!spot) {
    return {
      card: {
        left: Math.round((vw - width) / 2),
        top: Math.round(Math.max(TITLE_BAR + EDGE, TITLE_BAR + (vh - TITLE_BAR - height) / 2)),
      },
      spot: { left: vw / 2, top: vh / 2, width: 0, height: 0 },
      pointer: null,
    };
  }

  const center = spot.left + spot.width / 2;
  // Hang the card under the control with its right part beneath it.
  const left = Math.round(Math.min(vw - width - EDGE, Math.max(EDGE, center - width + 72)));
  return {
    card: { left, top: Math.round(spot.top + spot.height + CARD_GAP) },
    spot,
    pointer: Math.min(width - 28, Math.max(28, center - left)),
  };
}

function Facts({ rows }: { rows: { label: string; value: ReactNode }[] }) {
  return (
    <dl className="divide-y divide-line rounded-panel border border-line bg-raised px-4">
      {rows.map((row) => (
        <div key={row.label} className="flex items-center justify-between gap-6 py-2.5 text-[13px]">
          <dt className="shrink-0 text-muted">{row.label}</dt>
          <dd className="min-w-0 truncate text-right font-medium text-fg">{row.value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** The one loud moment of the tour: the version the engine jumped to. */
function VersionJump({ from, to, was, now }: { from: string; to: string; was: string; now: string }) {
  return (
    <div className="flex items-end gap-5">
      <div>
        <div className="text-[26px] font-normal leading-none text-faint line-through decoration-1">
          {from}
        </div>
        <div className="mt-2 text-xs text-muted">{was}</div>
      </div>
      <Icon name="chevronRight" size={22} className="mb-[26px] shrink-0 text-faint" />
      <div>
        <div className="text-[40px] font-semibold leading-none tracking-[-0.02em] text-accent-text">
          {to}
        </div>
        <div className="mt-2 text-xs text-muted">{now}</div>
      </div>
    </div>
  );
}

/**
 * Mandatory tour shown once after the install lands on the new engine. It
 * cannot be skipped or closed: Next and Back only, and the last step's button
 * is the single place that marks it seen.
 */
export function OnboardingTour() {
  const { t } = useTranslation();
  const open = useStore(tourDue);
  const settings = useStore((s) => s.settings);
  const components = useStore((s) => s.components);
  const strategyCount = useStore((s) => s.strategies.length);
  const completeOnboarding = useStore((s) => s.completeOnboarding);
  const setPage = useStore((s) => s.setPage);

  const [index, setIndex] = useState(0);
  const [direction, setDirection] = useState<"next" | "back">("next");
  const [layout, setLayout] = useState<Layout | null>(null);
  const [settled, setSettled] = useState(false);
  const [saving, setSaving] = useState(false);
  const cardRef = useRef<HTMLDivElement>(null);
  const titleId = useId();

  const step = STEPS[index];
  const last = index === STEPS.length - 1;
  const anchor = ANCHORS[step];

  const place = useCallback(() => {
    if (cardRef.current) setLayout(computeLayout(cardRef.current, anchor));
  }, [anchor]);

  useEffect(() => {
    if (!open) {
      setIndex(0);
      setLayout(null);
      setSettled(false);
      return;
    }
    // The tour sits on top of the home screen.
    setPage("home");
  }, [open, setPage]);

  // Measure after every step change: the card's height depends on its content.
  useLayoutEffect(() => {
    if (!open) return;
    place();
    const card = cardRef.current;
    const observer = card ? new ResizeObserver(place) : null;
    if (card) observer?.observe(card);
    window.addEventListener("resize", place);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", place);
    };
  }, [open, index, place]);

  // Positions animate only once the first one is on screen.
  useEffect(() => {
    if (!open || !layout || settled) return;
    const frame = window.requestAnimationFrame(() => setSettled(true));
    return () => window.cancelAnimationFrame(frame);
  }, [open, layout, settled]);

  // Enter always advances: focus returns to the main button whenever it has
  // left the card (first paint, or the Back button disappearing on step one).
  // The card cannot take focus before it is placed, since it is hidden until then.
  const placed = layout !== null;
  useEffect(() => {
    const card = cardRef.current;
    if (!open || !placed || !card || card.contains(document.activeElement)) return;
    card.querySelector<HTMLButtonElement>("[data-primary]")?.focus({ preventScroll: true });
  }, [open, placed, index]);

  const go = useCallback((delta: 1 | -1) => {
    setDirection(delta === 1 ? "next" : "back");
    setIndex((current) => Math.min(STEPS.length - 1, Math.max(0, current + delta)));
  }, []);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        // There is no way out but through.
        e.preventDefault();
        e.stopPropagation();
        return;
      }
      if (e.key === "ArrowRight") {
        go(1);
        return;
      }
      if (e.key === "ArrowLeft") {
        go(-1);
        return;
      }
      if (e.key !== "Tab") return;
      // Keep focus on the tour's own buttons.
      const buttons = Array.from(
        cardRef.current?.querySelectorAll<HTMLButtonElement>("button:not([disabled])") ?? [],
      );
      if (buttons.length === 0) {
        e.preventDefault();
        return;
      }
      const first = buttons[0];
      const final = buttons[buttons.length - 1];
      const active = document.activeElement;
      const inside = cardRef.current?.contains(active) ?? false;
      if (e.shiftKey && (active === first || !inside)) {
        e.preventDefault();
        final.focus();
      } else if (!e.shiftKey && (active === final || !inside)) {
        e.preventDefault();
        first.focus();
      }
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [open, go]);

  if (!open || !settings) return null;

  async function finish() {
    setSaving(true);
    try {
      await completeOnboarding();
    } catch (e) {
      toast(errText(t, e), "fail");
    } finally {
      setSaving(false);
    }
  }

  const version = components?.zapret2Version ?? "2.0";
  const strategy = settings.selectedStrategyZapret2?.replace(/\.bat$/i, "") ?? "—";
  const migrated = settings.migratedFromZapret1;

  function content(id: StepId): { title: string; body: string; figure: ReactNode } {
    switch (id) {
      case "engine":
        return {
          title: t("onboarding.engine.title"),
          body: t("onboarding.engine.body"),
          figure: (
            <VersionJump
              from={LEGACY_VERSION}
              to={version}
              was={t("onboarding.engine.was")}
              now={t("onboarding.engine.now")}
            />
          ),
        };
      case "lua":
        return {
          title: t("onboarding.lua.title"),
          body: t("onboarding.lua.body"),
          figure: (
            <Facts
              rows={[
                { label: t("onboarding.lua.core"), value: "winws2.exe" },
                { label: t("onboarding.lua.rules"), value: t("onboarding.lua.rulesValue") },
                ...(strategyCount > 0
                  ? [{ label: t("onboarding.lua.strategies"), value: strategyCount }]
                  : []),
              ]}
            />
          ),
        };
      case "moved":
        return {
          title: migrated ? t("onboarding.moved.title") : t("onboarding.moved.titleAlready"),
          body: migrated ? t("onboarding.moved.body") : t("onboarding.moved.bodyAlready"),
          figure: (
            <Facts
              rows={[
                { label: t("onboarding.moved.strategy"), value: strategy },
                ...(migrated
                  ? [
                      {
                        label: t("onboarding.moved.lists"),
                        value: t("onboarding.moved.listsValue"),
                      },
                    ]
                  : []),
                {
                  label: t("onboarding.moved.legacy", { version: LEGACY_VERSION }),
                  value: components?.zapretInstalled
                    ? t("onboarding.moved.legacyKept")
                    : t("onboarding.moved.legacyOnDemand"),
                },
              ]}
            />
          ),
        };
      case "legacy":
        return {
          title: t("onboarding.legacy.title"),
          body: t("onboarding.legacy.body"),
          figure: (
            <Facts
              rows={[
                { label: t("onboarding.legacy.off"), value: t("onboarding.legacy.offValue") },
                {
                  label: t("onboarding.legacy.on"),
                  value: t("onboarding.legacy.onValue", { version: LEGACY_VERSION }),
                },
              ]}
            />
          ),
        };
      case "updates":
        return {
          title: t("onboarding.updates.title"),
          body: t("onboarding.updates.body", { version: LEGACY_VERSION }),
          figure: (
            <Facts
              rows={[
                {
                  label: `${t("engine.mainName")} ${version}`,
                  value: <Badge tone="ok">{t("onboarding.updates.live")}</Badge>,
                },
                {
                  label: `${t("engine.legacyName")} ${LEGACY_VERSION}`,
                  value: <Badge tone="off">{t("onboarding.updates.frozen")}</Badge>,
                },
              ]}
            />
          ),
        };
      case "rest":
        return {
          title: t("onboarding.rest.title"),
          body: t("onboarding.rest.body"),
          figure: (
            <Facts
              rows={[
                { label: "WARP", value: t("onboarding.rest.warp") },
                { label: t("onboarding.rest.service"), value: t("onboarding.rest.serviceValue") },
                { label: t("onboarding.rest.versions"), value: t("onboarding.rest.versionsValue") },
              ]}
            />
          ),
        };
      default: {
        const _exhaustive: never = id;
        return _exhaustive;
      }
    }
  }

  const current = content(step);
  const anchored = layout?.pointer != null;
  const moving = settled ? "duration-[420ms] ease-[var(--ease)]" : "duration-0";

  return createPortal(
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby={titleId}
      className="fixed inset-0 z-[80] overflow-hidden"
    >
      {/* The window can still be dragged by its title bar while the tour is up. */}
      <div data-tauri-drag-region className="absolute inset-x-0 top-0 h-9" />

      {layout && (
        <div
          aria-hidden
          className={cn(
            "ez-fade pointer-events-none absolute rounded-control shadow-[0_0_0_200vmax_var(--scrim)] transition-[left,top,width,height]",
            moving,
          )}
          style={layout.spot}
        >
          <span
            className={cn(
              "absolute inset-0 rounded-[inherit] ring-2 ring-accent transition-opacity duration-300",
              anchored ? "opacity-100" : "opacity-0",
            )}
          />
          {anchored && (
            <span
              key={step}
              className="ez-spot-ping absolute inset-0 rounded-[inherit] opacity-0 ring-2 ring-accent"
            />
          )}
        </div>
      )}

      <div
        ref={cardRef}
        data-state="open"
        className={cn(
          "ez-modal absolute w-[min(560px,calc(100vw-32px))] rounded-modal border border-line bg-panel shadow-[var(--shadow-modal)] transition-[left,top]",
          moving,
          !layout && "invisible",
        )}
        style={layout?.card ?? { left: 0, top: 0 }}
      >
        {layout?.pointer != null && (
          <span
            aria-hidden
            className="absolute -top-[7px] h-3.5 w-3.5 -translate-x-1/2 rotate-45 rounded-[3px] border-l border-t border-line bg-panel"
            style={{ left: layout.pointer }}
          />
        )}

        <div className="overflow-hidden px-9 pb-7 pt-9">
          <div key={step} data-dir={direction} className="ez-step flex min-h-[248px] flex-col">
            <h2
              id={titleId}
              className="text-balance text-[32px] font-semibold leading-[1.1] tracking-[-0.02em] text-fg"
            >
              {current.title}
            </h2>
            <p className="mt-4 max-w-[52ch] text-[15px] leading-relaxed text-muted">
              {current.body}
            </p>
            {current.figure && <div className="mt-auto pt-6">{current.figure}</div>}
          </div>
        </div>

        <div className="flex items-center justify-between gap-4 border-t border-line px-9 py-4">
          <div className="flex items-center gap-1.5">
            <span className="sr-only">
              {t("onboarding.progress", { current: index + 1, total: STEPS.length })}
            </span>
            {STEPS.map((id, i) => (
              <span
                key={id}
                aria-hidden
                className={cn(
                  "h-1.5 rounded-full transition-[width,background-color] duration-300 ease-[var(--ease)]",
                  i === index ? "w-6 bg-accent" : "w-1.5",
                  i < index && "bg-accent/45",
                  i > index && "bg-line-strong",
                )}
              />
            ))}
          </div>
          <div className="flex gap-2">
            {index > 0 && (
              <Button variant="ghost" disabled={saving} onClick={() => go(-1)}>
                {t("onboarding.back")}
              </Button>
            )}
            {last ? (
              <Button data-primary variant="primary" disabled={saving} onClick={() => void finish()}>
                {saving && <Spinner size={14} />}
                {t("onboarding.done")}
              </Button>
            ) : (
              <Button data-primary variant="primary" onClick={() => go(1)}>
                {t("onboarding.next")}
              </Button>
            )}
          </div>
        </div>
      </div>
    </div>,
    document.body,
  );
}
