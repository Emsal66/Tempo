import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type Health } from "../bindings";
import { Panel } from "../components/Panel";
import { formatRelativeTr } from "../i18n";
import { queryKeys, unwrap } from "../lib/ipc";
import { PauseControls } from "./status/PauseControls";
import { RunsList } from "./status/RunsList";

/** How often relative labels ("3 dakika önce") are re-rendered. */
const DISPLAY_TICK_MS = 30_000;

/**
 * Display-only re-render clock: bumps a counter every `intervalMs` with a self-rescheduling
 * timeout. It never calls IPC, invalidates queries or decides when jobs run; background work is
 * scheduled only in the Rust core.
 */
function useDisplayTick(intervalMs: number): number {
  const [tick, setTick] = useState(0);
  useEffect(() => {
    let handle: ReturnType<typeof setTimeout>;
    const arm = () => {
      handle = setTimeout(() => {
        setTick((n) => n + 1);
        arm();
      }, intervalMs);
    };
    arm();
    return () => clearTimeout(handle);
  }, [intervalMs]);
  return tick;
}

const HEALTH_DOT: Record<Health, string> = {
  Ok: "bg-emerald-500",
  Degraded: "bg-amber-500",
  Error: "bg-red-500",
};

const HEALTH_KEY: Record<
  Health,
  "status.health.ok" | "status.health.degraded" | "status.health.error"
> = {
  Ok: "status.health.ok",
  Degraded: "status.health.degraded",
  Error: "status.health.error",
};

/** Durum: temporary Phase 1 system status (D-06), updated live from StatusChanged events. */
export function StatusPage() {
  const { t } = useTranslation();
  useDisplayTick(DISPLAY_TICK_MS);
  const now = Date.now();

  const appInfo = useQuery({
    queryKey: queryKeys.appInfo,
    queryFn: () => commands.appInfo(),
    staleTime: Number.POSITIVE_INFINITY,
  });
  const status = useQuery({
    queryKey: queryKeys.status,
    queryFn: async () => unwrap(await commands.statusGet()),
  });
  const snap = status.data ?? null;

  return (
    <div className="flex flex-col gap-4">
      <Panel title={t("status.title")}>
        {snap ? (
          <div className="mb-4 flex items-center gap-2.5 text-[13px] font-medium">
            <span
              aria-hidden="true"
              className={`inline-block h-2 w-2 rounded-full ${HEALTH_DOT[snap.health]}`}
            />
            <span>{t(HEALTH_KEY[snap.health])}</span>
          </div>
        ) : null}

        <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2 text-[13px]">
          <dt className="text-neutral-500 dark:text-neutral-400">{t("status.lastCheck")}</dt>
          <dd className="font-medium tabular-nums">
            {snap?.lastCheckAtMs != null
              ? formatRelativeTr(snap.lastCheckAtMs, now)
              : t("status.never")}
          </dd>

          {snap?.lastResumeAtMs != null ? (
            <>
              <dt className="text-neutral-500 dark:text-neutral-400">{t("status.lastResume")}</dt>
              <dd className="font-medium tabular-nums">
                {formatRelativeTr(snap.lastResumeAtMs, now)}
              </dd>
            </>
          ) : null}

          <dt className="text-neutral-500 dark:text-neutral-400">{t("status.version")}</dt>
          <dd className="font-medium tabular-nums">{appInfo.data?.version ?? "–"}</dd>
        </dl>

        {snap && snap.lastCatchUpCount > 0 ? (
          <p className="mt-3 text-[12px] text-neutral-500 dark:text-neutral-400">
            {t("status.catchUp", { count: snap.lastCatchUpCount })}
          </p>
        ) : null}

        {snap ? (
          <div className="mt-4 border-t border-black/[0.06] pt-4 dark:border-white/[0.06]">
            <PauseControls pause={snap.pause} now={now} />
          </div>
        ) : null}
      </Panel>

      <RunsList runs={snap?.recentRuns ?? []} />
    </div>
  );
}
