// Ayarlar → Bildirimler (D-09, D-10, D-12): test toast, sound switch, strategy (smoke S-7),
// per-source switches, mute state with "Sesi şimdi aç", and mark-all-read when the section opens.
import { emit } from "@tauri-apps/api/event";
import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { SoundSettings } from "../bindings";
import bindingsSource from "../bindings.ts?raw";
import { formatTimeTr } from "../i18n";
import { useNavigateEvents } from "../lib/events";
import { SettingsPage } from "../routes/SettingsPage";
import { NotificationsSection } from "../routes/settings/NotificationsSection";
import { useNav } from "../state/nav";
import { callsOf, ipcCalls, renderWithQuery, setupIpc } from "./mockIpc";

const HOUR = 3_600_000;

const NAVIGATE_EVENT = (() => {
  const match = bindingsSource.match(/navigate: makeEvent<Navigate>\("([^"]+)"\)/);
  if (!match) throw new Error("navigate event missing from bindings.ts");
  return match[1];
})();

beforeEach(() => {
  useNav.setState({ page: "settings", section: null });
  // jsdom has no layout engine and therefore no scrollIntoView.
  Element.prototype.scrollIntoView = vi.fn();
});

afterEach(cleanup);

function sound(overrides: Partial<SoundSettings> = {}): SoundSettings {
  return { enabled: true, strategy: "toastAudio", perSource: {}, mutedUntilMs: null, ...overrides };
}

/** Echoes the written settings back, like the shell after saving them. */
const echo = (args: Record<string, unknown>) => args.settings;

/** The section plus the app-level Navigate subscription, as mounted by App.tsx. */
function LiveSection() {
  useNavigateEvents();
  return <NotificationsSection />;
}

describe("Bildirimler", () => {
  it("notifications_test_button: sends a test toast and confirms it", async () => {
    setupIpc({ sound_settings_get: () => sound(), notify_test: () => "n-1" });
    renderWithQuery(<NotificationsSection />);

    expect(await screen.findByRole("heading", { name: "Bildirimler" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Test bildirimi gönder" }));

    await waitFor(() => expect(callsOf("notify_test")).toHaveLength(1));
    expect(await screen.findByText("Test bildirimi gönderildi")).toBeTruthy();
  });

  it("notifications_test_button: a failure shows the error instead of the confirmation", async () => {
    setupIpc({
      sound_settings_get: () => sound(),
      notify_test: () => {
        throw { kind: "Notify", message: "kapalı" };
      },
    });
    renderWithQuery(<NotificationsSection />);

    fireEvent.click(await screen.findByRole("button", { name: "Test bildirimi gönder" }));
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.queryByText("Test bildirimi gönderildi")).toBeNull();
  });

  it("notifications_sound_toggle: the switch mirrors enabled and flips only that field", async () => {
    const initial = sound({ perSource: { updates: false } });
    setupIpc({ sound_settings_get: () => initial, sound_settings_set: echo });
    renderWithQuery(<NotificationsSection />);

    const toggle = await screen.findByRole("switch", { name: "Bildirim sesi" });
    await waitFor(() => expect(toggle.getAttribute("aria-checked")).toBe("true"));
    expect(screen.getByText("Her bildirimde kısa Mornfold sesi çalar.")).toBeTruthy();

    fireEvent.click(toggle);
    await waitFor(() => expect(callsOf("sound_settings_set")).toHaveLength(1));
    expect(callsOf("sound_settings_set")[0].args).toEqual({
      settings: { ...initial, enabled: false },
    });
    await waitFor(() =>
      expect(
        screen.getByRole("switch", { name: "Bildirim sesi" }).getAttribute("aria-checked"),
      ).toBe("false"),
    );
  });

  it("notifications_strategy: choosing Uygulama kendisi çalsın writes appPlayback", async () => {
    setupIpc({ sound_settings_get: () => sound(), sound_settings_set: echo });
    renderWithQuery(<NotificationsSection />);

    expect(await screen.findByRole("radiogroup", { name: "Ses yöntemi" })).toBeTruthy();
    const toast = await screen.findByRole("radio", { name: "Windows bildirimiyle çal" });
    await waitFor(() => expect((toast as HTMLInputElement).checked).toBe(true));

    fireEvent.click(screen.getByRole("radio", { name: "Uygulama kendisi çalsın" }));
    await waitFor(() => expect(callsOf("sound_settings_set")).toHaveLength(1));
    expect(callsOf("sound_settings_set")[0].args).toEqual({
      settings: sound({ strategy: "appPlayback" }),
    });
    await waitFor(() =>
      expect(
        (screen.getByRole("radio", { name: "Uygulama kendisi çalsın" }) as HTMLInputElement)
          .checked,
      ).toBe(true),
    );
  });

  it("notifications_per_source: Sistem and Güncellemeler switches write perSource", async () => {
    setupIpc({ sound_settings_get: () => sound(), sound_settings_set: echo });
    renderWithQuery(<NotificationsSection />);

    expect(await screen.findByText("Kaynak bazında ses")).toBeTruthy();
    const system = await screen.findByRole("switch", { name: "Sistem" });
    // A missing source plays, so both switches start on.
    await waitFor(() => expect(system.getAttribute("aria-checked")).toBe("true"));
    expect(screen.getByRole("switch", { name: "Güncellemeler" }).getAttribute("aria-checked")).toBe(
      "true",
    );

    fireEvent.click(system);
    await waitFor(() => expect(callsOf("sound_settings_set")).toHaveLength(1));
    expect(callsOf("sound_settings_set")[0].args).toEqual({
      settings: sound({ perSource: { system: false } }),
    });

    const updates = screen.getByRole("switch", { name: "Güncellemeler" });
    await waitFor(() => expect(updates.hasAttribute("disabled")).toBe(false));
    fireEvent.click(updates);
    await waitFor(() => expect(callsOf("sound_settings_set")).toHaveLength(2));
    expect(callsOf("sound_settings_set")[1].args).toEqual({
      settings: sound({ perSource: { system: false, updates: false } }),
    });
  });

  it("notifications_muted: a future mute shows its end time and Sesi şimdi aç unmutes", async () => {
    const until = Date.now() + HOUR;
    setupIpc({
      sound_settings_get: () => sound({ mutedUntilMs: until }),
      sound_unmute: () => sound(),
    });
    renderWithQuery(<NotificationsSection />);

    expect(await screen.findByText(`Sessiz · bitiş: ${formatTimeTr(until)}`)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Sesi şimdi aç" }));

    await waitFor(() => expect(callsOf("sound_unmute")).toHaveLength(1));
    await waitFor(() => expect(screen.queryByText(/Sessiz · bitiş/)).toBeNull());
    expect(screen.queryByRole("button", { name: "Sesi şimdi aç" })).toBeNull();
  });

  it("notifications_muted: a mute that already ended is not shown", async () => {
    setupIpc({ sound_settings_get: () => sound({ mutedUntilMs: Date.now() - HOUR }) });
    renderWithQuery(<NotificationsSection />);

    expect(await screen.findByRole("switch", { name: "Bildirim sesi" })).toBeTruthy();
    expect(screen.queryByText(/Sessiz · bitiş/)).toBeNull();
    expect(screen.queryByRole("button", { name: "Sesi şimdi aç" })).toBeNull();
  });

  it("notifications_marks_all_read_on_open: opening the section marks everything read once", async () => {
    setupIpc({ sound_settings_get: () => sound(), notifications_mark_all_read: () => 2 });
    renderWithQuery(<NotificationsSection />);

    await waitFor(() => expect(callsOf("notifications_mark_all_read")).toHaveLength(1));
    expect(await screen.findByRole("switch", { name: "Bildirim sesi" })).toBeTruthy();
    // StrictMode's double effect must not mark twice.
    expect(callsOf("notifications_mark_all_read")).toHaveLength(1);
  });

  it("notifications_mute_from_toast_visible: a toast mute appears after the Navigate event", async () => {
    let muted = false;
    const until = Date.now() + HOUR;
    setupIpc({ sound_settings_get: () => sound({ mutedUntilMs: muted ? until : null }) });
    renderWithQuery(<LiveSection />);
    expect(await screen.findByRole("switch", { name: "Bildirim sesi" })).toBeTruthy();
    expect(screen.queryByText(/Sessiz · bitiş/)).toBeNull();

    // The toast's "Sessize al" arm saves the mute on the Rust side, then navigates here.
    muted = true;
    await waitFor(async () => {
      await act(async () => {
        await emit(NAVIGATE_EVENT, { route: "settings", section: "notifications" });
      });
      expect(screen.getByText(`Sessiz · bitiş: ${formatTimeTr(until)}`)).toBeTruthy();
    });
    expect(screen.getByRole("button", { name: "Sesi şimdi aç" })).toBeTruthy();
  });

  it("is placed in Ayarlar after Genel and before Anahtarlar", async () => {
    setupIpc({ sound_settings_get: () => sound() });
    const { container } = renderWithQuery(<SettingsPage />);

    expect(await screen.findByRole("heading", { name: "Bildirimler" })).toBeTruthy();
    const ids = [...container.querySelectorAll("[id]")]
      .map((el) => el.id)
      .filter((id) => ["general", "notifications", "keys"].includes(id));
    expect(ids).toEqual(["general", "notifications", "keys"]);
    expect(ipcCalls.some((call) => call.cmd === "notifications_mark_all_read")).toBe(true);
  });
});
