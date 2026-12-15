import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { commands } from "../bindings";
import { Panel } from "../components/Panel";
import { queryKeys } from "../lib/ipc";

/** Durum: temporary Phase 1 system status (D-06). Plan 01-13 adds health, last check and runs. */
export function StatusPage() {
  const { t } = useTranslation();
  const appInfo = useQuery({
    queryKey: queryKeys.appInfo,
    queryFn: () => commands.appInfo(),
    staleTime: Number.POSITIVE_INFINITY,
  });

  return (
    <div className="flex flex-col gap-4">
      <Panel title={t("status.title")}>
        <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2 text-[13px]">
          <dt className="text-neutral-500 dark:text-neutral-400">{t("status.version")}</dt>
          <dd className="font-medium tabular-nums">{appInfo.data?.version ?? "–"}</dd>
        </dl>
      </Panel>
    </div>
  );
}
