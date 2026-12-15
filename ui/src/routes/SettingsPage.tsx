import { useTranslation } from "react-i18next";

/** Ayarlar: heading plus a vertical stack of sections (Task 2 adds Genel). */
export function SettingsPage() {
  const { t } = useTranslation();
  return (
    <div className="flex flex-col gap-6">
      <h1 className="text-[22px] font-semibold tracking-tight">{t("settings.title")}</h1>
      <div className="flex flex-col gap-4" />
    </div>
  );
}
