import { useEffect, useMemo, useState, type CSSProperties } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { useStore } from "../lib/store";
import { Button } from "./ui";

type TourStep = {
  anchor: string;
  titleKey: string;
  bodyKey: string;
  go?: "zapret" | "autopilot" | "home";
};

const STEPS: TourStep[] = [
  {
    anchor: "engine-toggle",
    titleKey: "zapret2Tour.step1Title",
    bodyKey: "zapret2Tour.step1Body",
    go: "home",
  },
  {
    anchor: "strategy-picker",
    titleKey: "zapret2Tour.step2Title",
    bodyKey: "zapret2Tour.step2Body",
    go: "home",
  },
  {
    anchor: "nav-zapret",
    titleKey: "zapret2Tour.step3Title",
    bodyKey: "zapret2Tour.step3Body",
    go: "zapret",
  },
  {
    anchor: "nav-autopilot",
    titleKey: "zapret2Tour.step4Title",
    bodyKey: "zapret2Tour.step4Body",
    go: "autopilot",
  },
  {
    anchor: "engine-toggle",
    titleKey: "zapret2Tour.step5Title",
    bodyKey: "zapret2Tour.step5Body",
    go: "home",
  },
];

function rectFor(anchor: string): DOMRect | null {
  const el = document.querySelector(`[data-tour="${anchor}"]`);
  if (!(el instanceof HTMLElement)) return null;
  return el.getBoundingClientRect();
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
    if (target.go === "zapret") {
      setPage("zapret");
      setZapretTab("service");
    } else if (target.go === "autopilot") {
      setPage("autopilot");
    } else {
      setPage("home");
    }
    const sync = () => setHole(rectFor(target.anchor));
    const timer = window.setTimeout(sync, 80);
    window.addEventListener("resize", sync);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("resize", sync);
    };
  }, [open, step, setPage, setZapretTab]);

  const pad = 8;
  const spotlight = useMemo(() => {
    if (!hole) return null;
    return {
      top: Math.max(12, hole.top - pad),
      left: Math.max(12, hole.left - pad),
      width: hole.width + pad * 2,
      height: hole.height + pad * 2,
    };
  }, [hole]);

  if (!open) return null;

  const cardStyle = spotlight
    ? {
        top: Math.min(
          window.innerHeight - 220,
          Math.max(16, spotlight.top + spotlight.height + 16),
        ),
        left: Math.min(window.innerWidth - 360, Math.max(16, spotlight.left)),
      }
    : { top: "30%", left: "50%", transform: "translateX(-50%)" };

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
        className="absolute w-[min(340px,calc(100vw-32px))] rounded-modal border border-line bg-panel p-4 shadow-[var(--shadow-modal)]"
        style={cardStyle as CSSProperties}
      >
        <div className="mb-1 text-xs text-muted">
          {t("zapret2Tour.progress", { current: step + 1, total: STEPS.length })}
        </div>
        <h2 className="text-base font-semibold text-fg">{t(current.titleKey)}</h2>
        <p className="mt-2 text-sm leading-relaxed text-muted">{t(current.bodyKey)}</p>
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
