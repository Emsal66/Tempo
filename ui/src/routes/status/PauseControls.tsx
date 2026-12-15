import { useMutation, useQueryClient } from "@tanstack/react-query";
import { ChevronDown, Pause, Play } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type PauseChoice, type PauseState, type StatusSnapshot } from "../../bindings";
import { formatTimeTr } from "../../i18n";
import { errorMessage, queryKeys, unwrap } from "../../lib/ipc";

const BUTTON =
  "inline-flex items-center gap-2 rounded-lg border border-black/[0.08] bg-white/60 px-3 py-1.5 text-[12.5px] font-medium text-neutral-700 transition-colors duration-150 hover:bg-white/90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#6D5DF5]/50 disabled:opacity-50 dark:border-white/[0.08] dark:bg-white/[0.05] dark:text-neutral-200 dark:hover:bg-white/[0.09]";

const MENU_ITEM =
  "w-full rounded-md px-2.5 py-1.5 text-left text-[12.5px] text-neutral-800 transition-colors duration-100 hover:bg-black/[0.05] focus-visible:bg-black/[0.05] focus-visible:outline-none dark:text-neutral-100 dark:hover:bg-white/[0.08] dark:focus-visible:bg-white/[0.08]";

const CHOICES: {
  choice: PauseChoice;
  key: "pause.oneHour" | "pause.untilTomorrow" | "pause.indefinite";
}[] = [
  { choice: "OneHour", key: "pause.oneHour" },
  { choice: "UntilTomorrow", key: "pause.untilTomorrow" },
  { choice: "Indefinite", key: "pause.indefinite" },
];

const dateFormat = new Intl.DateTimeFormat("tr-TR", { day: "numeric", month: "long" });

function startOfDay(ms: number): number {
  const d = new Date(ms);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

/** Whole local calendar days from `now` to `ms` (DST-safe via date arithmetic). */
function dayOffset(ms: number, now: number): number {
  return Math.round((startOfDay(ms) - startOfDay(now)) / 86_400_000);
}

type PauseControlsProps = {
  pause: PauseState | null;
  now: number;
};

/** "Tümünü duraklat" with 1 saat / Yarına kadar / Ben açana kadar, or the pause label + Devam et (D-13). */
export function PauseControls({ pause, now }: PauseControlsProps) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const menuId = useId();
  const [open, setOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);

  const onSnapshot = (snap: StatusSnapshot) => {
    queryClient.setQueryData(queryKeys.status, snap);
  };

  const pauseSet = useMutation({
    mutationFn: async (choice: PauseChoice) => unwrap(await commands.pauseSet(choice)),
    onMutate: () => setError(null),
    onSuccess: onSnapshot,
    onError: (err) => setError(errorMessage(err)),
  });

  const pauseResume = useMutation({
    mutationFn: async () => unwrap(await commands.pauseResume()),
    onMutate: () => setError(null),
    onSuccess: onSnapshot,
    onError: (err) => setError(errorMessage(err)),
  });

  // Close the popover on Escape or a click outside it.
  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    const onPointer = (event: PointerEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("keydown", onKey);
    document.addEventListener("pointerdown", onPointer);
    return () => {
      document.removeEventListener("keydown", onKey);
      document.removeEventListener("pointerdown", onPointer);
    };
  }, [open]);

  const choose = (choice: PauseChoice) => {
    setOpen(false);
    pauseSet.mutate(choice);
  };

  const errorLine = error ? (
    <p role="alert" className="mt-2 text-[12px] text-[#C42B1C] dark:text-[#FF99A4]">
      {t("errors.generic", { message: error })}
    </p>
  ) : null;

  if (pause) {
    return (
      <div>
        <div className="flex items-center justify-between gap-4">
          <span className="text-[13px] text-neutral-700 dark:text-neutral-200">
            {pauseLabel(pause, now, t)}
          </span>
          <button
            type="button"
            className={BUTTON}
            onClick={() => pauseResume.mutate()}
            disabled={pauseResume.isPending}
          >
            <Play size={14} strokeWidth={1.5} aria-hidden="true" />
            {t("pause.resume")}
          </button>
        </div>
        {errorLine}
      </div>
    );
  }

  return (
    <div ref={rootRef} className="relative">
      <button
        type="button"
        className={BUTTON}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((value) => !value)}
        disabled={pauseSet.isPending}
      >
        <Pause size={14} strokeWidth={1.5} aria-hidden="true" />
        {t("pause.menu")}
        <ChevronDown size={13} strokeWidth={1.5} aria-hidden="true" />
      </button>
      {open ? (
        <div
          id={menuId}
          role="menu"
          className="absolute left-0 z-10 mt-1.5 flex w-48 flex-col gap-0.5 rounded-lg border border-black/[0.08] bg-white/90 p-1 shadow-lg backdrop-blur-xl dark:border-white/[0.08] dark:bg-neutral-900/90"
        >
          {CHOICES.map(({ choice, key }) => (
            <button
              key={choice}
              type="button"
              role="menuitem"
              className={MENU_ITEM}
              onClick={() => choose(choice)}
            >
              {t(key)}
            </button>
          ))}
        </div>
      ) : null}
      {errorLine}
    </div>
  );
}

type Translate = ReturnType<typeof useTranslation>["t"];

/** "Duraklatıldı · devam: yarın 00:00" or "Duraklatıldı · siz açana kadar". */
function pauseLabel(pause: PauseState, now: number, t: Translate): string {
  if (pause.untilMs == null) return t("pause.status.indefinite");
  const time = formatTimeTr(pause.untilMs);
  const offset = dayOffset(pause.untilMs, now);
  const when =
    offset <= 0
      ? t("pause.when.today", { time })
      : offset === 1
        ? t("pause.when.tomorrow", { time })
        : t("pause.when.date", { date: dateFormat.format(pause.untilMs), time });
  return t("pause.status.until", { when });
}
