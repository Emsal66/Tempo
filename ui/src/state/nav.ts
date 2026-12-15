import { create } from "zustand";

export type Page = "status" | "settings";

/** Settings sections that can be scrolled to (`id` of the section wrapper). */
export type SettingsSection = "general" | "notifications" | "keys" | "updates";

type NavState = {
  page: Page;
  /** Section to scroll into view after navigating; `null` means top of the page. */
  section: SettingsSection | null;
  setPage: (page: Page) => void;
  goTo: (page: Page, section?: SettingsSection) => void;
};

export const useNav = create<NavState>((set) => ({
  page: "status",
  section: null,
  setPage: (page) => set({ page, section: null }),
  goTo: (page, section) => set({ page, section: section ?? null }),
}));
