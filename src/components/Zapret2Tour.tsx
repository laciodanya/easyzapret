import { useEffect, useMemo, useState, type CSSProperties } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { useStore, type ZapretTab } from "../lib/store";
import { Button } from "./ui";

type TourGo = {
  page: "home" | "zapret" | "autopilot";
  tab?: ZapretTab;
};

type TourStep = {
  anchor: string;
  /** Fallback when the primary panel is not mounted yet. */
  fallbackAnchor?: string;
  titleKey: string;
  bodyKey: string;
  go: TourGo;
};

const STEPS: TourStep[] = [
  {
    anchor: "engine-toggle",
    titleKey: "zapret2Tour.step1Title",
    bodyKey: "zapret2Tour.step1Body",
    go: { page: "home" },
  },
  {
    anchor: "strategy-picker",
    titleKey: "zapret2Tour.step2Title",
    bodyKey: "zapret2Tour.step2Body",
    go: { page: "home" },
  },
  {
    anchor: "service-panel",
    fallbackAnchor: "nav-zapret",
    titleKey: "zapret2Tour.step3Title",
    bodyKey: "zapret2Tour.step3Body",
    go: { page: "zapret", tab: "service" },
  },
  {
    anchor: "tests-panel",
    fallbackAnchor: "nav-zapret",
    titleKey: "zapret2Tour.step4Title",
    bodyKey: "zapret2Tour.step4Body",
    go: { page: "zapret", tab: "tests" },
  },
  {
    anchor: "lists-panel",
    fallbackAnchor: "nav-zapret",
    titleKey: "zapret2Tour.step5Title",
    bodyKey: "zapret2Tour.step5Body",
    go: { page: "zapret", tab: "lists" },
  },
  {
    anchor: "nav-autopilot",
    titleKey: "zapret2Tour.step6Title",
    bodyKey: "zapret2Tour.step6Body",
    go: { page: "autopilot" },
  },
  {
    anchor: "engine-toggle",
    titleKey: "zapret2Tour.step7Title",
    bodyKey: "zapret2Tour.step7Body",
    go: { page: "home" },
  },
];

function rectFor(anchor: string): DOMRect | null {
  const el = document.querySelector(`[data-tour="${anchor}"]`);
  if (!(el instanceof HTMLElement)) return null;
  const rect = el.getBoundingClientRect();
  if (rect.width < 2 || rect.height < 2) return null;
  return rect;
}

function resolveHole(step: TourStep): DOMRect | null {
  return rectFor(step.anchor) ?? (step.fallbackAnchor ? rectFor(step.fallbackAnchor) : null);
}

export function Zapret2Tour({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useTranslation();
  const setPage = useStore((s) => s.setPage);
  const setZapretTab = useStore((s) => s.setZapretTab);
  const [step, setStep] = useState(0);
  const [hole, setHole] = useState<DOMRect | null>(null);

  const current = STEPS[step] ?? STEPS[0];
  const last = step >= STEPS.length - 1;

  useEffect(() => {
    if (!open) {
      setStep(0);
      setHole(null);
      return;
    }
    const target = STEPS[step];
    // Navigate first so anchors exist under the right page/tab.
    if (target.go.tab) {
      setZapretTab(target.go.tab);
    } else {
      setPage(target.go.page);
    }
    setHole(null);

    let cancelled = false;
    let attempts = 0;
    let timer = 0;

    const sync = () => {
      if (cancelled) return;
      const rect = resolveHole(target);
      if (rect) {
        setHole(rect);
        return;
      }
      attempts += 1;
      if (attempts < 60) {
        timer = window.setTimeout(sync, 50);
      } else {
        // Keep the card even if spotlight never finds the node.
        setHole(null);
      }
    };

    timer = window.setTimeout(sync, 80);
    const onResize = () => {
      const rect = resolveHole(target);
      if (rect) setHole(rect);
    };
    window.addEventListener("resize", onResize);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      window.removeEventListener("resize", onResize);
    };
  }, [open, step, setPage, setZapretTab]);

  const pad = 8;
  const spotlight = useMemo(() => {
    if (!hole) return null;
    return {
      top: Math.max(12, hole.top - pad),
      left: Math.max(12, hole.left - pad),
      width: hole.width + pad * 2,
      height: Math.min(hole.height + pad * 2, window.innerHeight - 24),
    };
  }, [hole]);

  if (!open) return null;

  const cardStyle = spotlight
    ? {
        top: Math.min(
          window.innerHeight - 280,
          Math.max(16, spotlight.top + Math.min(spotlight.height, 120) + 16),
        ),
        left: Math.min(window.innerWidth - 380, Math.max(16, spotlight.left)),
      }
    : { top: "28%", left: "50%", transform: "translateX(-50%)" };

  return createPortal(
    <div className="fixed inset-0 z-[80]" role="dialog" aria-modal="true">
      <div className="absolute inset-0 bg-[color:var(--scrim)]" />
      {spotlight && (
        <div
          className="pointer-events-none absolute rounded-panel shadow-[0_0_0_9999px_var(--scrim)] ring-2 ring-accent transition-[top,left,width,height] duration-300 ease-[var(--ease)] motion-reduce:transition-none"
          style={{
            top: spotlight.top,
            left: spotlight.left,
            width: spotlight.width,
            height: spotlight.height,
          }}
        />
      )}
      <div
        className="absolute z-[81] w-[min(380px,calc(100vw-32px))] rounded-modal border border-line bg-panel p-4 shadow-[var(--shadow-modal)]"
        style={cardStyle as CSSProperties}
      >
        <div className="mb-1 text-xs text-muted">
          {t("zapret2Tour.progress", { current: step + 1, total: STEPS.length })}
        </div>
        <h2 className="text-base font-semibold text-fg">{t(current.titleKey)}</h2>
        <p className="mt-2 whitespace-pre-line text-sm leading-relaxed text-muted">
          {t(current.bodyKey)}
        </p>
        <div className="mt-4 flex justify-end gap-2">
          <Button variant="ghost" onClick={onClose}>
            {t("zapret2Tour.skip")}
          </Button>
          {last ? (
            <Button variant="primary" onClick={onClose}>
              {t("zapret2Tour.done")}
            </Button>
          ) : (
            <Button variant="primary" onClick={() => setStep((s) => s + 1)}>
              {t("zapret2Tour.next")}
            </Button>
          )}
        </div>
      </div>
    </div>,
    document.body,
  );
}
