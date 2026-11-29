import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { isPermissionGranted, requestPermission } from "@tauri-apps/plugin-notification";
import { setupAutopilotListener, useStore } from "./lib/store";
import { BootSplash } from "./components/BootSplash";
import { Sidebar } from "./components/Sidebar";
import { TitleBar } from "./components/TitleBar";
import { SetupModal } from "./components/SetupModal";
import { UpdatesModal } from "./components/UpdatesModal";
import { WhatsNewModal } from "./components/WhatsNewModal";
import { Toasts } from "./components/Toasts";
import { Zapret2Tour } from "./components/Zapret2Tour";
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
  const initError = useStore((s) => s.initError);
  const page = useStore((s) => s.page);
  const appInfo = useStore((s) => s.appInfo);
  const init = useStore((s) => s.init);
  const refreshStatus = useStore((s) => s.refreshStatus);
  const zapret2TourOpen = useStore((s) => s.zapret2TourOpen);
  const closeZapret2Tour = useStore((s) => s.closeZapret2Tour);
  const scroller = useRef<HTMLDivElement>(null);

  useEffect(() => {
    scroller.current?.scrollTo({ top: 0 });
  }, [page]);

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
        const { settings, checkUpdates } = useStore.getState();
        if (settings?.checkUpdatesOnStart) {
          checkUpdates().catch(() => {});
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
      <div className="flex min-h-0 flex-1">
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
      <SetupModal />
      <UpdatesModal />
      <WhatsNewModal />
      <Zapret2Tour open={zapret2TourOpen} onClose={closeZapret2Tour} />
      <Toasts />
    </div>
  );
}
