import { useEffect, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../lib/api";
import { errText } from "../lib/errors";
import { formatClock } from "../lib/format";
import { activeStrategy, HOME_SERVICES, mergeSettings, useStore } from "../lib/store";
import { waitForStatus } from "../lib/status";
import type { ServiceHealth, ZapretEngine } from "../lib/types";
import { Icon, type IconName } from "../components/icons";
import { PowerButton } from "../components/PowerButton";
import { StrategyPickerModal } from "../components/StrategyPickerModal";
import {
  Badge,
  ConfirmModal,
  IconButton,
  StatusDot,
  Switch,
  type Tone,
} from "../components/ui";
import { toast } from "../lib/toast";

type ToggleAction = "starting" | "stopping" | null;

const SERVICE_TONE: Record<ServiceHealth["state"], Tone> = {
  ok: "ok",
  partial: "warn",
  down: "fail",
};

function ServiceItem({ id, health }: { id: string; health?: ServiceHealth }) {
  const { t } = useTranslation();
  return (
    <div className="flex items-center gap-2.5 text-[13px]">
      <StatusDot tone={health ? SERVICE_TONE[health.state] : "off"} size={7} />
      <span className={health ? "text-fg" : "text-muted"}>{t(`services.${id}`)}</span>
      <span className="ml-auto tabular-nums text-faint">
        {health ? `${health.ok}/${health.total}` : "—"}
      </span>
    </div>
  );
}

function Tile({
  label,
  on,
  busy,
  disabled,
  icon,
  onClick,
  extra,
}: {
  label: string;
  on: boolean;
  busy: boolean;
  disabled: boolean;
  icon: IconName;
  onClick: () => void;
  extra?: ReactNode;
}) {
  return (
    <div className="flex w-28 flex-col items-center gap-2 text-center">
      <PowerButton size="md" icon={icon} on={on} busy={busy} disabled={disabled} label={label} onClick={onClick} />
      <div className="text-[13px] font-medium">{label}</div>
      {extra}
    </div>
  );
}

export function HomePage() {
  const { t } = useTranslation();
  const {
    status,
    settings,
    components,
    setPage,
    updateSettings,
    serviceHealth,
    serviceCheckedAt,
    serviceChecking,
    checkServices,
  } = useStore();

  const [zapretAction, setZapretAction] = useState<ToggleAction>(null);
  const [tgAction, setTgAction] = useState<ToggleAction>(null);
  const [warpAction, setWarpAction] = useState<ToggleAction>(null);
  const [error, setError] = useState<string | null>(null);
  const [pickerOpen, setPickerOpen] = useState(false);
  const [engineConfirm, setEngineConfirm] = useState<ZapretEngine | null>(null);
  const [engineBusy, setEngineBusy] = useState(false);
  const openZapret2Tour = useStore((s) => s.openZapret2Tour);

  const zapret = status?.zapret;
  const tg = status?.tg;
  const warp = status?.warp;
  const engine = settings?.engine ?? "zapret1";
  const zapret2 = engine === "zapret2";
  const zapretOn = !!zapret?.running && zapret.engine === engine;
  const viaService = zapretOn && zapret?.launchSource === "service";
  const strategyName = viaService
    ? (zapret?.serviceStrategy ?? t("home.noStrategy"))
    : ((zapret?.currentStrategy ?? activeStrategy(settings))?.replace(/\.bat$/i, "") ??
      t("home.noStrategy"));
  const zapretReady = zapret2
    ? !!components?.zapret2Installed
    : !!components?.zapretInstalled;

  // Re-check reachability shortly after Zapret comes up, unless a recent result exists.
  useEffect(() => {
    if (!zapretOn) return;
    const fresh = serviceCheckedAt && Date.now() - serviceCheckedAt.getTime() < 10 * 60_000;
    if (fresh) return;
    const timer = window.setTimeout(() => void checkServices(), 3500);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [zapretOn]);

  async function confirmEngineSwitch() {
    if (!engineConfirm) return;
    setEngineBusy(true);
    setError(null);
    try {
      const result = await api.setZapretEngine(engineConfirm);
      useStore.setState({ settings: mergeSettings(result.settings) });
      await Promise.all([
        useStore.getState().refreshComponents(),
        useStore.getState().refreshStrategies(),
        useStore.getState().refreshStatus(),
      ]);
      setEngineConfirm(null);
      toast(
        result.engine === "zapret2" ? t("engine.switchedTo2") : t("engine.switchedTo1"),
        "ok",
      );
      if (result.showTour) openZapret2Tour();
    } catch (e) {
      setError(errText(t, e));
      toast(errText(t, e), "fail");
      // Teardown may have stopped the previous engine — refresh so the UI
      // doesn't keep showing a stale "running" state.
      void useStore.getState().refreshStatus();
    } finally {
      setEngineBusy(false);
    }
  }

  async function toggleZapret(value: boolean) {
    setError(null);
    if (!zapretReady) {
      setError(t("errors.not_installed"));
      if (!zapret2) setPage("settings");
      else setEngineConfirm("zapret2");
      return;
    }
    setZapretAction(value ? "starting" : "stopping");
    try {
      if (value) {
        const strategy = zapret?.currentStrategy ?? activeStrategy(settings);
        if (!strategy) {
          setError(t("home.noStrategy"));
          setPickerOpen(true);
          return;
        }
        await api.startZapret(strategy);
      } else {
        await api.stopZapret();
      }
      const ready = await waitForStatus(
        (next) =>
          value
            ? next.zapret.running && next.zapret.engine === engine
            : !next.zapret.running || next.zapret.engine !== engine,
        (next) => useStore.setState({ status: next }),
        30_000,
      );
      if (!ready) setError(t(value ? "home.startTimeout" : "home.stopTimeout"));
    } catch (e) {
      setError(errText(t, e));
    } finally {
      setZapretAction(null);
    }
  }

  async function toggleTg(value: boolean) {
    setError(null);
    if (!components?.tgInstalled) {
      setError(t("errors.not_installed"));
      setPage("telegram");
      return;
    }
    setTgAction(value ? "starting" : "stopping");
    try {
      if (value) await api.startTg();
      else await api.stopTg();
      const ready = await waitForStatus(
        (next) => next.tg.running === value,
        (next) => useStore.setState({ status: next }),
        20_000,
      );
      if (!ready) setError(t(value ? "home.startTimeout" : "home.stopTimeout"));
    } catch (e) {
      setError(errText(t, e));
    } finally {
      setTgAction(null);
    }
  }

  async function toggleWarp(value: boolean) {
    setError(null);
    if (value && !warp?.installed) {
      setError(t("errors.warp_not_installed"));
      setPage("warp");
      return;
    }
    if (value && !zapretOn) {
      setError(t("warp.needZapret"));
      return;
    }
    setWarpAction(value ? "starting" : "stopping");
    try {
      if (value) await api.warpConnect();
      else await api.warpDisconnect();
      const ready = await waitForStatus(
        (next) => next.warp.connected === value,
        (next) => useStore.setState({ status: next }),
        40_000,
      );
      if (!ready) setError(t(value ? "home.startTimeout" : "home.stopTimeout"));
    } catch (e) {
      setError(errText(t, e));
    } finally {
      setWarpAction(null);
    }
  }

  const serviceProblems = HOME_SERVICES.flatMap((id) => {
    const health = serviceHealth[id];
    if (!health || health.state === "ok") return [];
    const detail =
      health.failed.length > 0
        ? t("home.failedTargets", { list: health.failed.slice(0, 3).join(", ") })
        : health.bulkBlocked
          ? t("home.bulkBlocked")
          : t(`home.svc_${health.state}`);
    return [`${t(`services.${id}`)}: ${detail}`];
  });

  return (
    <div className="space-y-7">
      <section className="flex flex-col items-center gap-4 text-center">
        <PowerButton
          on={zapretAction ? zapretAction === "starting" : zapretOn}
          busy={zapretAction !== null}
          disabled={!zapretReady && !zapretOn}
          label="Zapret"
          onClick={() => void toggleZapret(!zapretOn)}
        />
        <div className="min-h-9">
          <h1 className="text-2xl font-semibold leading-tight">
            {zapret2 ? t("engine.homeTitle2") : "Zapret"}
          </h1>
          <p className={error ? "mt-1.5 max-w-md text-sm text-fail" : "mt-1.5 text-sm text-muted"}>
            {error ?? (viaService ? t("home.viaService", { name: strategyName }) : null)}
          </p>
          {zapret?.conflicts?.map((conflict) => (
            <p key={conflict.pid} className="max-w-md text-sm text-warn">
              {t("home.foreignWinws", { pid: conflict.pid, path: conflict.path })}
            </p>
          ))}
        </div>
        <div
          data-tour="engine-toggle"
          className="flex items-center gap-3 rounded-panel border border-line bg-panel px-3 py-2"
        >
          <Badge tone={zapret2 ? "warn" : "off"}>{t("engine.beta")}</Badge>
          <span className="text-sm text-fg">{t("engine.toggleLabel")}</span>
          <Switch
            checked={zapret2}
            disabled={engineBusy || zapretAction !== null}
            onChange={(on) => setEngineConfirm(on ? "zapret2" : "zapret1")}
          />
        </div>
        <button
          type="button"
          data-tour="strategy-picker"
          disabled={viaService}
          onClick={() => setPickerOpen(true)}
          className="flex min-w-64 items-center justify-between gap-4 rounded-panel border border-line bg-panel px-4 py-2.5 text-left transition-colors enabled:hover:border-line-strong disabled:opacity-50"
        >
          <span className="min-w-0">
            <span className="block text-xs text-muted">{t("home.strategyLabel")}</span>
            <span className="block truncate text-sm font-medium">{strategyName}</span>
          </span>
          <Icon name="chevronDown" size={16} className="shrink-0 text-muted" />
        </button>
      </section>

      <section className="flex items-start justify-center gap-12">
        <Tile
          label={t("home.tgShort")}
          on={tgAction ? tgAction === "starting" : !!tg?.running}
          busy={tgAction !== null}
          disabled={!components?.tgInstalled && !tg?.running}
          icon="send"
          onClick={() => void toggleTg(!tg?.running)}
        />
        <Tile
          label={t("home.warpShort")}
          on={warpAction ? warpAction === "starting" : !!warp?.connected}
          busy={warpAction !== null}
          disabled={!warp?.installed && !warp?.connected}
          icon="cloud"
          onClick={() => void toggleWarp(!warp?.connected)}
        />
        <Tile
          label={t("home.autopilotTitle")}
          on={!!settings?.autopilot.enabled}
          busy={false}
          disabled={!settings}
          icon="activity"
          onClick={() =>
            settings &&
            void updateSettings({ autopilot: { ...settings.autopilot, enabled: !settings.autopilot.enabled } })
          }
          extra={
            <button
              type="button"
              onClick={() => setPage("autopilot")}
              className="text-xs text-muted underline-offset-2 hover:text-fg hover:underline"
            >
              {t("home.configure")}
            </button>
          }
        />
      </section>

      <section className="mt-14 border-t border-line pt-5">
        <div className="mb-3.5 flex items-center justify-between gap-3">
          <h2 className="text-[13px] font-medium text-muted">
            {t("home.servicesTitle")}
            {serviceCheckedAt && (
              <span className="ml-2 font-normal text-faint">
                {t("home.checkedAt", { time: formatClock(serviceCheckedAt) })}
              </span>
            )}
          </h2>
          <IconButton
            icon="refresh"
            label={serviceChecking ? t("home.checking") : t("home.check")}
            disabled={serviceChecking}
            className={serviceChecking ? "[&_svg]:animate-spin" : undefined}
            onClick={() => void checkServices()}
          />
        </div>
        <div className="grid grid-cols-2 gap-x-8 gap-y-2.5 md:grid-cols-4">
          {HOME_SERVICES.map((id) => (
            <ServiceItem key={id} id={id} health={serviceHealth[id]} />
          ))}
        </div>
        {serviceProblems.length > 0 && (
          <ul className="mt-3.5 space-y-1 text-xs text-muted">
            {serviceProblems.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        )}
      </section>

      <StrategyPickerModal open={pickerOpen} onClose={() => setPickerOpen(false)} />

      <ConfirmModal
        open={engineConfirm !== null}
        title={
          engineConfirm === "zapret2" ? t("engine.confirmTo2Title") : t("engine.confirmTo1Title")
        }
        confirmLabel={
          engineConfirm === "zapret2" ? t("engine.confirmTo2Action") : t("engine.confirmTo1Action")
        }
        tone="primary"
        busy={engineBusy}
        onClose={() => {
          if (!engineBusy) setEngineConfirm(null);
        }}
        onConfirm={() => void confirmEngineSwitch()}
      >
        <div className="space-y-3 text-sm text-muted">
          {(engineConfirm === "zapret2"
            ? [
                t("engine.confirmTo2Body1"),
                t("engine.confirmTo2Body2"),
                t("engine.confirmTo2Body3"),
                components?.zapret2Installed
                  ? t("engine.confirmTo2BodyInstalled")
                  : t("engine.confirmTo2BodyDownload"),
              ]
            : [t("engine.confirmTo1Body1"), t("engine.confirmTo1Body2")]
          ).map((line) => (
            <p key={line}>{line}</p>
          ))}
        </div>
      </ConfirmModal>

    </div>
  );
}
