import { useTranslation } from "react-i18next";
import type { JobRunView, RunStatus } from "../../bindings";
import { Panel } from "../../components/Panel";
import { formatTimeTr } from "../../i18n";

const STATUS_KEY: Record<
  RunStatus,
  "status.runs.running" | "status.runs.ok" | "status.runs.failed" | "status.runs.timedOut"
> = {
  Running: "status.runs.running",
  Ok: "status.runs.ok",
  Failed: "status.runs.failed",
  TimedOut: "status.runs.timedOut",
};

const STATUS_TONE: Record<RunStatus, string> = {
  Running: "text-neutral-500 dark:text-neutral-400",
  Ok: "text-emerald-600 dark:text-emerald-400",
  Failed: "text-red-600 dark:text-red-400",
  TimedOut: "text-amber-600 dark:text-amber-400",
};

type RunsListProps = {
  runs: JobRunView[];
};

/** Son çalışmalar: recent job runs, newest first; catch-up runs carry a "telafi" pill (SHELL-06). */
export function RunsList({ runs }: RunsListProps) {
  const { t } = useTranslation();

  return (
    <Panel title={t("status.runs.title")}>
      {runs.length === 0 ? (
        <p className="text-[13px] text-neutral-500 dark:text-neutral-400">
          {t("status.runs.empty")}
        </p>
      ) : (
        <ul className="flex flex-col divide-y divide-black/[0.05] dark:divide-white/[0.05]">
          {runs.map((run) => (
            <li
              key={run.id}
              className="flex items-center gap-3 py-2 text-[13px] first:pt-0 last:pb-0"
            >
              <span className="w-12 shrink-0 tabular-nums text-neutral-500 dark:text-neutral-400">
                {formatTimeTr(run.startedAtMs)}
              </span>
              <span className="min-w-0 flex-1 truncate font-medium">{t(`job.${run.jobId}`)}</span>
              {run.catchUp ? (
                <span className="rounded-full bg-[#6D5DF5]/10 px-2 py-0.5 text-[11px] font-medium text-[#5B4BE0] dark:bg-[#6D5DF5]/20 dark:text-[#B4ABFF]">
                  {t("status.runs.catchUp")}
                </span>
              ) : null}
              <span
                className={`shrink-0 text-[12px] ${STATUS_TONE[run.status]}`}
                title={run.error ?? undefined}
              >
                {t(STATUS_KEY[run.status])}
              </span>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}
