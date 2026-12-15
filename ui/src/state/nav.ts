import { create } from "zustand";

export type Page = "status" | "settings";

/** Settings sections that can be scrolled to (`id` of the section wrapper). */
export type SettingsSection = "general" | "notifications" | "keys" | "updates";

const SETTINGS_SECTIONS: readonly string[] = [
  "general",
  "notifications",
  "keys",
  "updates",
] satisfies readonly SettingsSection[];

/** Narrows an untrusted section id (e.g. from a Navigate payload) to a known section. */
export function isSettingsSection(value: unknown): value is SettingsSection {
  return typeof value === "string" && SETTINGS_SECTIONS.includes(value);
}

type NavState = {
  page: Page;
  /** Section to scroll into view after navigating; `null` means top of the page. */
  section: SettingsSection | null;
  /**
   * Bumped by every `goTo`, so a repeated activation of the same section (a second toast click)
   * scrolls again even though `section` did not change.
   */
  seq: number;
  setPage: (page: Page) => void;
  goTo: (page: Page, section?: SettingsSection) => void;
};

export const useNav = create<NavState>((set) => ({
  page: "status",
  section: null,
  seq: 0,
  setPage: (page) => set({ page, section: null }),
  goTo: (page, section) => set((state) => ({ page, section: section ?? null, seq: state.seq + 1 })),
}));
