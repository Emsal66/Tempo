import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { FolderOpen } from "lucide-react";
import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "../../bindings";
import { Panel } from "../../components/Panel";
import { Switch } from "../../components/Switch";
import { errorMessage, queryKeys, unwrap } from "../../lib/ipc";

/** Ayarlar → Genel: start at Windows sign-in (SHELL-03) and open the local log folder. */
export function GeneralSection() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const labelId = useId();
  const hintId = useId();
  const [error, setError] = useState<string | null>(null);

  const autostart = useQuery({
    queryKey: queryKeys.autostart,
    queryFn: async () => unwrap(await commands.autostartGet()),
  });

  const setAutostart = useMutation({
    mutationFn: async (enabled: boolean) => unwrap(await commands.autostartSet(enabled)),
    onMutate: async (enabled) => {
      setError(null);
      await queryClient.cancelQueries({ queryKey: queryKeys.autostart });
      const previous = queryClient.getQueryData<boolean>(queryKeys.autostart);
      queryClient.setQueryData(queryKeys.autostart, enabled);
      return { previous };
    },
    onError: (err, _enabled, context) => {
      queryClient.setQueryData(queryKeys.autostart, context?.previous ?? false);
      setError(errorMessage(err));
    },
    // The shell reads the Run key back after writing it, so its answer is the truth.
    onSuccess: (actual) => {
      queryClient.setQueryData(queryKeys.autostart, actual);
    },
  });

  const openLogs = useMutation({
    mutationFn: async () => unwrap(await commands.openLogDir()),
    onMutate: () => setError(null),
    onError: (err) => setError(errorMessage(err)),
  });

  const loadError = autostart.error ? errorMessage(autostart.error) : null;
  const shownError = error ?? loadError;

  return (
    <Panel title={t("settings.general.title")}>
      <div className="flex flex-col divide-y divide-black/[0.06] dark:divide-white/[0.06]">
        <div className="flex items-center justify-between gap-6 pb-4">
          <div className="flex flex-col gap-0.5">
            <span id={labelId} className="text-[13px] font-medium">
              {t("settings.autostart.label")}
            </span>
            <span id={hintId} className="text-[12px] text-neutral-500 dark:text-neutral-400">
              {t("settings.autostart.hint")}
            </span>
          </div>
          <Switch
            checked={autostart.data ?? false}
            onChange={(enabled) => setAutostart.mutate(enabled)}
            labelledBy={labelId}
            describedBy={hintId}
            disabled={!autostart.isSuccess || setAutostart.isPending}
          />
        </div>

        <div className="flex items-center justify-start pt-4">
          <button
            type="button"
            onClick={() => openLogs.mutate()}
            disabled={openLogs.isPending}
            className="inline-flex items-center gap-2 rounded-lg border border-black/[0.08] bg-white/60 px-3 py-1.5 text-[12.5px] font-medium text-neutral-700 transition-colors duration-150 hover:bg-white/90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#6D5DF5]/50 disabled:opacity-50 dark:border-white/[0.08] dark:bg-white/[0.05] dark:text-neutral-200 dark:hover:bg-white/[0.09]"
          >
            <FolderOpen size={14} strokeWidth={1.5} aria-hidden="true" />
            {t("settings.logs.open")}
          </button>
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
