import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { isPermissionGranted, requestPermission } from "@tauri-apps/plugin-notification";
import { onboardingBlocking, setupAutopilotListener, useStore } from "./lib/store";
import { BootSplash } from "./components/BootSplash";
import { Snowfall, useWinter } from "./components/Winter";
import { EngineMigrationScreen } from "./components/EngineMigrationScreen";
import { OnboardingTour } from "./components/OnboardingTour";
import { Sidebar } from "./components/Sidebar";
import { TitleBar } from "./components/TitleBar";
import { SetupModal } from "./components/SetupModal";
import { UpdatesModal } from "./components/UpdatesModal";
import { WhatsNewModal } from "./components/WhatsNewModal";
import { Toasts } from "./components/Toasts";
import { HomePage } from "./pages/Home";
import { ZapretPage } from "./pages/Zapret";
import { AutopilotPage } from "./pages/Autopilot";
import { TelegramPage } from "./pages/Telegram";
import { WarpPage } from "./pages/Warp";
import { LogsPage } from "./pages/Logs";
import { SettingsPage } from "./pages/Settings";

function pollDelayMs(): number {
  const { status, settings } = useStore.getState();
  const busy =
    status?.autopilot?.checking ||
    status?.testsRunning ||
    settings?.autopilot?.enabled;
  return busy ? 8000 : 4000;
}

export default function App() {
  const { t } = useTranslation();
  const ready = useStore((s) => s.ready);
  const winter = useWinter();
  const initError = useStore((s) => s.initError);
  const page = useStore((s) => s.page);
  const appInfo = useStore((s) => s.appInfo);
  const init = useStore((s) => s.init);
  const refreshStatus = useStore((s) => s.refreshStatus);
  // The migration screen or the mandatory tour owns the window.
  const blocking = useStore(onboardingBlocking);
  const scroller = useRef<HTMLDivElement>(null);
  const shell = useRef<HTMLDivElement>(null);

  useEffect(() => {
    scroller.current?.scrollTo({ top: 0 });
  }, [page]);

  // Nothing behind a blocking screen can be reached with the keyboard either.
  useEffect(() => {
    if (shell.current) shell.current.inert = blocking;
  }, [blocking, ready]);

  useEffect(() => {
    init();
    const cleanupAp = setupAutopilotListener();
    void (async () => {
      try {
        if (!(await isPermissionGranted())) {
          await requestPermission();
        }
      } catch {
        // Notifications are best-effort when the window is minimized.
      }
    })();

    let timer: ReturnType<typeof setTimeout>;
    const schedule = () => {
      timer = setTimeout(() => {
        refreshStatus().finally(schedule);
      }, pollDelayMs());
    };
    schedule();

    const updatesInterval = setInterval(
      () => {
        const state = useStore.getState();
        if (state.settings?.checkUpdatesOnStart && !onboardingBlocking(state)) {
          state.checkUpdates().catch(() => {});
        }
      },
      60 * 60 * 1000,
    );

    return () => {
      cleanupAp();
      clearTimeout(timer);
      clearInterval(updatesInterval);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  if (!ready) {
    return (
      <div className="flex h-full flex-col bg-app text-fg">
        <TitleBar />
        <div className="min-h-0 flex-1">
          <BootSplash />
        </div>
      </div>
    );
  }

  return (
    <div className="flex h-full flex-col bg-app text-fg">
      <TitleBar />
      <div ref={shell} className={`relative flex min-h-0 flex-1${winter ? " ez-winter" : ""}`}>
        {winter && !blocking && <Snowfall />}
        <Sidebar />
        <main className="flex min-w-0 flex-1 flex-col">
          {initError && (
            <div className="border-b border-warn/30 bg-warn-soft px-6 py-2 text-center text-[13px] font-medium text-warn">
              {t("errors.initFailed")}
            </div>
          )}
          {appInfo && appInfo.isWindows && !appInfo.isAdmin && (
            <div className="border-b border-fail/30 bg-fail-soft px-6 py-2 text-center text-[13px] font-medium text-fail">
              {t("adminWarning")}
            </div>
          )}
          <div ref={scroller} className="min-h-0 flex-1 overflow-y-auto">
            <div key={page} className="ez-page mx-auto w-full max-w-[900px] px-8 pb-12 pt-8">
              {page === "home" && <HomePage />}
              {page === "autopilot" && <AutopilotPage />}
              {page === "zapret" && <ZapretPage />}
              {page === "telegram" && <TelegramPage />}
              {page === "warp" && <WarpPage />}
              {page === "logs" && <LogsPage />}
              {page === "settings" && <SettingsPage />}
            </div>
          </div>
        </main>
      </div>
      {/* No other dialog opens on top of, or underneath, a blocking screen. */}
      {!blocking && (
        <>
          <SetupModal />
          <UpdatesModal />
          <WhatsNewModal />
        </>
      )}
      <EngineMigrationScreen />
      <OnboardingTour />
      <Toasts />
    </div>
  );
}
