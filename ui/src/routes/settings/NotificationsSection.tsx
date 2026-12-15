import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { BellOff, Check, Send } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type SoundSettings, type SoundStrategy } from "../../bindings";
import { Panel } from "../../components/Panel";
import { Switch } from "../../components/Switch";
import { formatTimeTr } from "../../i18n";
import { errorMessage, queryKeys, unwrap } from "../../lib/ipc";

const BUTTON =
  "inline-flex items-center gap-1.5 rounded-lg border border-black/[0.08] bg-white/60 px-2.5 py-1 text-[12.5px] font-medium text-neutral-700 transition-colors duration-150 hover:bg-white/90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#6D5DF5]/50 disabled:opacity-50 dark:border-white/[0.08] dark:bg-white/[0.05] dark:text-neutral-200 dark:hover:bg-white/[0.09]";
const PRIMARY =
  "inline-flex items-center gap-1.5 rounded-lg bg-[#6D5DF5] px-3 py-1.5 text-[12.5px] font-medium text-white shadow-sm transition-colors duration-150 hover:bg-[#5E4EE8] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#6D5DF5]/50 disabled:opacity-50";
const HINT = "text-[12px] text-neutral-500 dark:text-neutral-400";

/** Every field present, with the core defaults for missing ones (`SoundSettings::default`). */
type Sound = {
  enabled: boolean;
  strategy: SoundStrategy;
  perSource: Record<string, boolean>;
  mutedUntilMs: number | null;
};

function normalize(settings: SoundSettings): Sound {
  return {
    enabled: settings.enabled ?? true,
    strategy: settings.strategy ?? "toastAudio",
    perSource: { ...(settings.perSource ?? {}) },
    mutedUntilMs: settings.mutedUntilMs ?? null,
  };
}

/** Re-renders when `untilMs` passes, so an expired mute row disappears on its own. */
function useExpiry(untilMs: number | null): boolean {
  const [, setTick] = useState(0);
  const active = untilMs !== null && untilMs > Date.now();

  useEffect(() => {
    if (untilMs === null) return;
    const delay = untilMs - Date.now();
    if (delay <= 0) return;
    // setTimeout overflows above ~24.8 days; a longer mute re-arms on the next render.
    const timer = window.setTimeout(() => setTick((n) => n + 1), Math.min(delay + 50, 2 ** 31 - 1));
    return () => window.clearTimeout(timer);
  }, [untilMs]);

  return active;
}

/**
 * Ayarlar → Bildirimler (D-09, D-10): test toast, global sound switch, sound strategy (smoke S-7),
 * per-source switches and the current mute with "Sesi şimdi aç". Opening the section counts as
 * reading the notifications, so the tray dot clears even if the window was already visible (D-12).
 */
export function NotificationsSection() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const soundLabelId = useId();
  const soundHintId = useId();
  const strategyLabelId = useId();
  const strategyName = useId();
  const perSourceId = useId();
  const sourceIdPrefix = useId();
  const [error, setError] = useState<string | null>(null);
  const [sent, setSent] = useState(false);

  // Mark everything read once per mount; the ref survives StrictMode's double effect.
  const markedRead = useRef(false);
  useEffect(() => {
    if (markedRead.current) return;
    markedRead.current = true;
    commands
      .notificationsMarkAllRead()
      .then((result) => {
        if (result.status === "error") console.error("mark read failed", result.error);
      })
      .catch((err: unknown) => console.error("mark read failed", errorMessage(err)));
  }, []);

  const sound = useQuery({
    queryKey: queryKeys.sound,
    queryFn: async () => unwrap(await commands.soundSettingsGet()),
  });
  const current = sound.data ? normalize(sound.data) : null;
  const muted = useExpiry(current?.mutedUntilMs ?? null);

  const save = useMutation({
    mutationFn: async (next: Sound) => unwrap(await commands.soundSettingsSet(next)),
    onMutate: async (next) => {
      setError(null);
      await queryClient.cancelQueries({ queryKey: queryKeys.sound });
      const previous = queryClient.getQueryData<SoundSettings>(queryKeys.sound);
      queryClient.setQueryData(queryKeys.sound, next);
      return { previous };
    },
    onError: (err, _next, context) => {
      if (context?.previous) queryClient.setQueryData(queryKeys.sound, context.previous);
      setError(errorMessage(err));
    },
    // The shell validates and stores the settings; its answer is the truth.
    onSuccess: (stored) => queryClient.setQueryData(queryKeys.sound, stored),
  });

  const unmute = useMutation({
    mutationFn: async () => unwrap(await commands.soundUnmute()),
    onMutate: () => setError(null),
    onError: (err) => setError(errorMessage(err)),
    onSuccess: (stored) => queryClient.setQueryData(queryKeys.sound, stored),
  });

  const sendTest = useMutation({
    mutationFn: async () => unwrap(await commands.notifyTest()),
    onMutate: () => {
      setError(null);
      setSent(false);
    },
    onError: (err) => setError(errorMessage(err)),
    onSuccess: () => setSent(true),
  });

  const update = (patch: Partial<Sound>) => {
    if (current) save.mutate({ ...current, ...patch });
  };
  const locked = !current || save.isPending;

  const strategies: { value: SoundStrategy; label: string }[] = [
    { value: "toastAudio", label: t("settings.sound.strategy.toast") },
    { value: "appPlayback", label: t("settings.sound.strategy.app") },
  ];
  // Only the sources the shell accepts (`KNOWN_SOURCES`); a missing entry plays.
  const sources: { id: string; label: string }[] = [
    { id: "system", label: t("settings.sound.source.system") },
    { id: "updates", label: t("settings.sound.source.updates") },
  ];

  const loadError = sound.error ? errorMessage(sound.error) : null;
  const shownError = error ?? loadError;

  return (
    <Panel title={t("settings.notifications.title")}>
      <div className="flex flex-col divide-y divide-black/[0.06] dark:divide-white/[0.06]">
        <div className="flex items-center gap-3 pb-4">
          <button
            type="button"
            className={PRIMARY}
            onClick={() => sendTest.mutate()}
            disabled={sendTest.isPending}
          >
            <Send size={13} strokeWidth={1.75} aria-hidden="true" />
            {t("settings.notifications.test")}
          </button>
          <span role="status" className="min-h-[1em]">
            <AnimatePresence>
              {sent ? (
                <motion.span
                  key="sent"
                  initial={{ opacity: 0, x: -4 }}
                  animate={{ opacity: 1, x: 0 }}
                  exit={{ opacity: 0 }}
                  transition={{ duration: 0.18, ease: "easeOut" }}
                  className="inline-flex items-center gap-1.5 text-[12px] text-[#107C10] dark:text-[#6CCB5F]"
                >
                  <Check size={13} strokeWidth={2} aria-hidden="true" />
                  {t("settings.notifications.sent")}
                </motion.span>
              ) : null}
            </AnimatePresence>
          </span>
        </div>

        <AnimatePresence initial={false}>
          {muted && current?.mutedUntilMs ? (
            <motion.div
              key="muted"
              initial={{ opacity: 0, height: 0 }}
              animate={{ opacity: 1, height: "auto" }}
              exit={{ opacity: 0, height: 0 }}
              transition={{ duration: 0.2, ease: "easeOut" }}
              className="overflow-hidden"
            >
              <div className="flex items-center justify-between gap-4 py-4">
                <span className="inline-flex items-center gap-2 text-[13px] font-medium text-neutral-700 dark:text-neutral-200">
                  <BellOff size={14} strokeWidth={1.5} aria-hidden="true" />
                  {t("settings.sound.muted", { time: formatTimeTr(current.mutedUntilMs) })}
                </span>
                <button
                  type="button"
                  className={BUTTON}
                  onClick={() => unmute.mutate()}
                  disabled={unmute.isPending}
                >
                  {t("settings.sound.unmute")}
                </button>
              </div>
            </motion.div>
          ) : null}
        </AnimatePresence>

        <div className="flex items-center justify-between gap-6 py-4">
          <div className="flex flex-col gap-0.5">
            <span id={soundLabelId} className="text-[13px] font-medium">
              {t("settings.sound.label")}
            </span>
            <span id={soundHintId} className={HINT}>
              {t("settings.sound.hint")}
            </span>
          </div>
          <Switch
            checked={current?.enabled ?? false}
            onChange={(enabled) => update({ enabled })}
            labelledBy={soundLabelId}
            describedBy={soundHintId}
            disabled={locked}
          />
        </div>

        <div className="flex items-center justify-between gap-6 py-4">
          <span id={strategyLabelId} className="text-[13px] font-medium">
            {t("settings.sound.strategy.label")}
          </span>
          <div
            role="radiogroup"
            aria-labelledby={strategyLabelId}
            className="inline-flex shrink-0 items-center gap-0.5 rounded-lg bg-black/[0.04] p-0.5 dark:bg-white/[0.06]"
          >
            {strategies.map(({ value, label }) => (
              <label
                key={value}
                className="cursor-pointer rounded-md px-2.5 py-1 text-[12px] font-medium text-neutral-500 transition-colors duration-150 has-checked:bg-white has-checked:text-neutral-900 has-checked:shadow-[0_1px_2px_rgba(0,0,0,0.08)] has-focus-visible:ring-2 has-focus-visible:ring-[#6D5DF5]/50 has-disabled:cursor-not-allowed has-disabled:opacity-60 dark:text-neutral-400 dark:has-checked:bg-white/[0.12] dark:has-checked:text-neutral-100"
              >
                <input
                  type="radio"
                  name={strategyName}
                  value={value}
                  checked={current?.strategy === value}
                  onChange={() => update({ strategy: value })}
                  disabled={locked}
                  className="sr-only"
                />
                {label}
              </label>
            ))}
          </div>
        </div>

        <div className="flex flex-col gap-3 pt-4">
          <span id={perSourceId} className="text-[13px] font-medium">
            {t("settings.sound.perSource")}
          </span>
          <ul aria-labelledby={perSourceId} className="flex flex-col gap-2.5">
            {sources.map(({ id, label }) => {
              const labelId = `${sourceIdPrefix}-${id}`;
              return (
                <li key={id} className="flex items-center justify-between gap-6 pl-0.5">
                  <span
                    id={labelId}
                    className="text-[12.5px] text-neutral-700 dark:text-neutral-300"
                  >
                    {label}
                  </span>
                  <Switch
                    checked={current ? current.perSource[id] !== false : false}
                    onChange={(on) =>
                      current && update({ perSource: { ...current.perSource, [id]: on } })
                    }
                    labelledBy={labelId}
                    disabled={locked}
                  />
                </li>
              );
            })}
          </ul>
        </div>
      </div>

      {shownError ? (
        <p role="alert" className="mt-3 text-[12px] text-[#C42B1C] dark:text-[#FF99A4]">
          {t("errors.generic", { message: shownError })}
        </p>
      ) : null}
    </Panel>
  );
}
