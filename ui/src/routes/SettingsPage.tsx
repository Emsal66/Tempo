import { type ComponentType, useEffect } from "react";
import { useTranslation } from "react-i18next";
import { type SettingsSection, useNav } from "../state/nav";
import { GeneralSection } from "./settings/GeneralSection";
import { KeysSection } from "./settings/KeysSection";
import { NotificationsSection } from "./settings/NotificationsSection";

/**
 * Sections in display order. Each is wrapped in an element whose `id` is its key so
 * `useNav().goTo("settings", key)` can scroll it into view. Plan 01-17 adds the updates section.
 */
const SECTIONS: { key: SettingsSection; Component: ComponentType }[] = [
  { key: "general", Component: GeneralSection },
  { key: "notifications", Component: NotificationsSection },
  { key: "keys", Component: KeysSection },
];

/** Ayarlar: heading plus a vertical stack of sections. */
export function SettingsPage() {
  const { t } = useTranslation();
  const section = useNav((state) => state.section);
  // Changes on every goTo, so a second toast click for the same section scrolls again.
  const seq = useNav((state) => state.seq);

  // biome-ignore lint/correctness/useExhaustiveDependencies: seq only re-triggers the scroll.
  useEffect(() => {
    if (!section) return;
    document.getElementById(section)?.scrollIntoView({ behavior: "smooth", block: "start" });
  }, [section, seq]);

  return (
    <div className="flex flex-col gap-6">
      <h1 className="text-[22px] font-semibold tracking-tight">{t("settings.title")}</h1>
      <div className="flex flex-col gap-4">
        {SECTIONS.map(({ key, Component }) => (
          <div key={key} id={key} className="scroll-mt-6">
            <Component />
          </div>
        ))}
      </div>
    </div>
  );
}
