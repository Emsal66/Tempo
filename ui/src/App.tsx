import { AnimatePresence, MotionConfig, motion } from "motion/react";
import { useEffect } from "react";
import { commands } from "./bindings";
import { TitleBar } from "./components/TitleBar";
import { useStatusEvents } from "./lib/events";
import { SettingsPage } from "./routes/SettingsPage";
import { StatusPage } from "./routes/StatusPage";
import { useNav } from "./state/nav";

// Module-level so StrictMode's double effect and any remount still signal readiness only once.
let uiReadySent = false;

/** Re-arms the one-shot ui_ready signal. Tests only. */
export function resetUiReadyGuard(): void {
  uiReadySent = false;
}

function signalUiReady(): void {
  if (uiReadySent) return;
  uiReadySent = true;
  commands
    .uiReady()
    .then((result) => {
      if (result.status === "error") console.error("ui_ready failed", result.error);
    })
    .catch((error: unknown) => console.error("ui_ready failed", error));
}

/** Temporary Phase 1 window (D-06): custom title bar over Mica, Durum and Ayarlar pages. */
export default function App() {
  const page = useNav((state) => state.page);
  // One app-wide StatusChanged subscription keeps the status query live (no polling).
  useStatusEvents();

  // Tell the shell the first frame is ready so it can show the window without a flash (D-07).
  useEffect(() => {
    signalUiReady();
  }, []);

  return (
    <MotionConfig reducedMotion="user">
      <div className="flex h-full flex-col text-neutral-900 dark:text-neutral-100">
        <TitleBar />
        <main className="min-h-0 flex-1 overflow-y-auto">
          <div className="mx-auto max-w-3xl px-8 py-6">
            <AnimatePresence mode="wait" initial={false}>
              <motion.div
                key={page}
                initial={{ opacity: 0, y: 4 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.15, ease: "easeOut" }}
              >
                {page === "status" ? <StatusPage /> : <SettingsPage />}
              </motion.div>
            </AnimatePresence>
          </div>
        </main>
      </div>
    </MotionConfig>
  );
}
