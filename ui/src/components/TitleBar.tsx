import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Minus, Square, X } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import markUrl from "../assets/mornfold-mark.svg";
import { type Page, useNav } from "../state/nav";

function logWindowError(error: unknown) {
  console.error("window control failed", error);
}

/** Tracks the maximised state so the middle button can switch between "Büyüt" and "Önceki boyut". */
function useIsMaximized(): boolean {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const win = getCurrentWindow();
    let active = true;
    const refresh = () => {
      win
        .isMaximized()
        .then((value) => {
          if (active) setMaximized(value);
        })
        .catch(logWindowError);
    };
    refresh();
    const unlisten = win.onResized(refresh);
    return () => {
      active = false;
      unlisten.then((stop) => stop()).catch(logWindowError);
    };
  }, []);

  return maximized;
}

const NAV_ITEMS: { page: Page; labelKey: "nav.status" | "nav.settings" }[] = [
  { page: "status", labelKey: "nav.status" },
  { page: "settings", labelKey: "nav.settings" },
];

type ControlProps = {
  label: string;
  onClick: () => void;
  danger?: boolean;
  children: ReactNode;
};

function WindowControl({ label, onClick, danger = false, children }: ControlProps) {
  const hover = danger
    ? "hover:bg-[#C42B1C] hover:text-white active:bg-[#C42B1C]/90"
    : "hover:bg-black/[0.05] dark:hover:bg-white/[0.08] active:bg-black/[0.08] dark:active:bg-white/[0.12]";
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={onClick}
      className={`flex h-10 w-[46px] items-center justify-center text-neutral-600 transition-colors duration-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[#6D5DF5]/60 dark:text-neutral-300 ${hover}`}
    >
      {children}
    </button>
  );
}

/**
 * Custom window chrome (D-06): drag region, Mornfold mark, page navigation and window controls.
 * The close button asks the window to close; the shell intercepts CloseRequested and hides the
 * window to the tray instead (D-14).
 */
export function TitleBar() {
  const { t } = useTranslation();
  const page = useNav((state) => state.page);
  const setPage = useNav((state) => state.setPage);
  const maximized = useIsMaximized();
  const win = getCurrentWindow();

  return (
    <header
      data-tauri-drag-region
      className="relative flex h-10 shrink-0 items-center justify-between select-none"
    >
      <div data-tauri-drag-region className="flex items-center gap-2 pl-4">
        <span
          aria-hidden="true"
          data-tauri-drag-region
          className="size-4 bg-current text-neutral-800 dark:text-neutral-200"
          style={{
            mask: `url("${markUrl}") center / contain no-repeat`,
            WebkitMask: `url("${markUrl}") center / contain no-repeat`,
          }}
        />
        <span
          data-tauri-drag-region
          className="text-[13px] font-medium tracking-tight text-neutral-800 dark:text-neutral-200"
        >
          {t("app.name")}
        </span>
      </div>

      <nav
        data-tauri-drag-region
        className="absolute left-1/2 flex -translate-x-1/2 items-center gap-0.5 rounded-lg bg-black/[0.035] p-0.5 dark:bg-white/[0.05]"
      >
        {NAV_ITEMS.map((item) => {
          const active = page === item.page;
          return (
            <button
              key={item.page}
              type="button"
              aria-current={active ? "page" : undefined}
              onClick={() => setPage(item.page)}
              className={`rounded-md px-3 py-1 text-[12.5px] font-medium transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#6D5DF5]/60 ${
                active
                  ? "bg-black/[0.06] text-neutral-900 shadow-[0_1px_0_rgba(0,0,0,0.04)] dark:bg-white/10 dark:text-neutral-50"
                  : "text-neutral-500 hover:text-neutral-800 dark:text-neutral-400 dark:hover:text-neutral-200"
              }`}
            >
              {t(item.labelKey)}
            </button>
          );
        })}
      </nav>

      <div className="flex items-center">
        <WindowControl
          label={t("titlebar.minimize")}
          onClick={() => {
            win.minimize().catch(logWindowError);
          }}
        >
          <Minus size={15} strokeWidth={1.25} />
        </WindowControl>
        <WindowControl
          label={maximized ? t("titlebar.restore") : t("titlebar.maximize")}
          onClick={() => {
            win.toggleMaximize().catch(logWindowError);
          }}
        >
          {maximized ? (
            <Copy size={12} strokeWidth={1.25} className="-scale-x-100" />
          ) : (
            <Square size={12} strokeWidth={1.25} />
          )}
        </WindowControl>
        <WindowControl
          label={t("titlebar.close")}
          danger
          onClick={() => {
            win.close().catch(logWindowError);
          }}
        >
          <X size={16} strokeWidth={1.25} />
        </WindowControl>
      </div>
    </header>
  );
}
