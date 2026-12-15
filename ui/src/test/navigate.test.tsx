// Toast activations (D-08): the shell's Navigate event (warm) and the ui_ready result (cold start)
// open the right page and Settings section; a mute done from the toast reaches the sound query.
import { useQuery } from "@tanstack/react-query";
import { emit } from "@tauri-apps/api/event";
import { act, cleanup, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App, { resetUiReadyGuard } from "../App";
import { commands, type Navigate, type SoundSettings, type StatusSnapshot } from "../bindings";
import bindingsSource from "../bindings.ts?raw";
import { useNavigateEvents, useStatusEvents } from "../lib/events";
import { queryKeys, unwrap } from "../lib/ipc";
import { SettingsPage } from "../routes/SettingsPage";
import { useNav } from "../state/nav";
import { callsOf, renderWithQuery, setupIpc } from "./mockIpc";

const HOUR = 3_600_000;

// Event names come from the generated bindings, so a rename on the Rust side breaks these tests.
function eventName(field: string, type: string): string {
  const match = bindingsSource.match(new RegExp(`${field}: makeEvent<${type}>\\("([^"]+)"\\)`));
  if (!match) throw new Error(`${field} event missing from bindings.ts`);
  return match[1];
}
const NAVIGATE_EVENT = eventName("navigate", "Navigate");
const STATUS_EVENT = eventName("statusChanged", "StatusChanged");

const scrollIntoView = vi.fn();

beforeEach(() => {
  resetUiReadyGuard();
  useNav.setState({ page: "status", section: null });
  scrollIntoView.mockReset();
  // jsdom has no layout engine and therefore no scrollIntoView.
  Element.prototype.scrollIntoView = scrollIntoView;
});

afterEach(cleanup);

function sound(overrides: Partial<SoundSettings> = {}): SoundSettings {
  return { enabled: true, strategy: "toastAudio", perSource: {}, mutedUntilMs: null, ...overrides };
}

function statusSnapshot(): StatusSnapshot {
  return {
    version: "0.1.0",
    lastCheckAtMs: null,
    lastResumeAtMs: null,
    lastCatchUpCount: 0,
    health: "Ok",
    pause: null,
    update: { kind: "Idle" },
    vault: "Unlocked",
    unread: 0,
    recentRuns: [],
  };
}

/** Mounts only the app-level subscriptions. */
function Listeners() {
  useNavigateEvents();
  useStatusEvents();
  return null;
}

/**
 * Observes the sound query like the Bildirimler section does, so invalidations refetch it
 * (React Query refetches active queries only).
 */
function SoundProbe() {
  useNavigateEvents();
  useStatusEvents();
  const query = useQuery({
    queryKey: queryKeys.sound,
    queryFn: async () => unwrap(await commands.soundSettingsGet()),
  });
  if (!query.data) return null;
  return <p>{query.data.mutedUntilMs ? "probe:muted" : "probe:unmuted"}</p>;
}

/** Emits until the asynchronously registered listener has reacted. */
async function emitUntil(event: string, payload: unknown, check: () => void): Promise<void> {
  await waitFor(async () => {
    await act(async () => {
      await emit(event, payload);
    });
    check();
  });
}

describe("toast navigation", () => {
  it("navigate_event: settings/notifications opens Ayarlar at Bildirimler", async () => {
    setupIpc();
    renderWithQuery(<Listeners />);
    const payload: Navigate = { route: "settings", section: "notifications" };

    await emitUntil(NAVIGATE_EVENT, payload, () => {
      expect(useNav.getState().page).toBe("settings");
    });
    expect(useNav.getState().section).toBe("notifications");
  });

  it("navigate_event_status: status and home both open Durum", async () => {
    setupIpc();
    renderWithQuery(<Listeners />);

    useNav.setState({ page: "settings", section: "keys" });
    await emitUntil(NAVIGATE_EVENT, { route: "status", section: null }, () => {
      expect(useNav.getState().page).toBe("status");
    });
    expect(useNav.getState().section).toBeNull();

    useNav.setState({ page: "settings", section: null });
    await emitUntil(NAVIGATE_EVENT, { route: "home", section: null }, () => {
      expect(useNav.getState().page).toBe("status");
    });
  });

  it("navigate_event: an unknown section opens the page without a section", async () => {
    setupIpc();
    renderWithQuery(<Listeners />);

    await emitUntil(NAVIGATE_EVENT, { route: "settings", section: "<img src=x>" }, () => {
      expect(useNav.getState().page).toBe("settings");
    });
    expect(useNav.getState().section).toBeNull();
  });

  it("navigate_pending_on_ready: a pending route from ui_ready opens Ayarlar on first render", async () => {
    setupIpc({ ui_ready: () => ({ route: "settings", section: "notifications" }) });
    renderWithQuery(<App />);

    expect(await screen.findByRole("heading", { level: 1, name: "Ayarlar" })).toBeTruthy();
    expect(useNav.getState().section).toBe("notifications");
    expect(callsOf("ui_ready")).toHaveLength(1);
  });

  it("navigate_pending_on_ready: a null result keeps Durum", async () => {
    setupIpc({ ui_ready: () => null });
    renderWithQuery(<App />);

    await waitFor(() => expect(callsOf("ui_ready")).toHaveLength(1));
    expect(await screen.findByText("0.1.0")).toBeTruthy();
    expect(useNav.getState().page).toBe("status");
    expect(screen.queryByRole("heading", { level: 1, name: "Ayarlar" })).toBeNull();
  });

  it("navigate_scrolls_to_section: a section change scrolls its wrapper into view", async () => {
    setupIpc();
    useNav.setState({ page: "settings", section: null });
    renderWithQuery(<SettingsPage />);
    expect(scrollIntoView).not.toHaveBeenCalled();

    act(() => {
      useNav.getState().goTo("settings", "keys");
    });

    await waitFor(() => expect(scrollIntoView).toHaveBeenCalled());
    const target = scrollIntoView.mock.contexts.at(-1) as Element;
    expect(target.id).toBe("keys");
    expect(scrollIntoView).toHaveBeenLastCalledWith({ behavior: "smooth", block: "start" });
  });

  it("navigate_scrolls_to_section: a repeated activation of the same section scrolls again", async () => {
    setupIpc();
    useNav.setState({ page: "settings", section: null });
    renderWithQuery(<SettingsPage />);

    act(() => {
      useNav.getState().goTo("settings", "keys");
    });
    await waitFor(() => expect(scrollIntoView).toHaveBeenCalled());
    const before = scrollIntoView.mock.calls.length;

    act(() => {
      useNav.getState().goTo("settings", "keys");
    });
    await waitFor(() => expect(scrollIntoView.mock.calls.length).toBeGreaterThan(before));
  });

  it("navigate_invalidates_sound: Navigate to Bildirimler refetches the sound settings", async () => {
    let muted = false;
    setupIpc({
      sound_settings_get: () => sound({ mutedUntilMs: muted ? Date.now() + HOUR : null }),
    });
    renderWithQuery(<SoundProbe />);
    expect(await screen.findByText("probe:unmuted")).toBeTruthy();
    expect(callsOf("sound_settings_get")).toHaveLength(1);

    // The toast's "Sessize al" arm saves the mute on the Rust side before it navigates.
    muted = true;
    await emitUntil(NAVIGATE_EVENT, { route: "settings", section: "notifications" }, () => {
      expect(screen.getByText("probe:muted")).toBeTruthy();
    });
    expect(callsOf("sound_settings_get").length).toBeGreaterThanOrEqual(2);
  });

  it("status_changed_invalidates_sound: every StatusChanged refetches the sound settings", async () => {
    let muted = false;
    setupIpc({
      sound_settings_get: () => sound({ mutedUntilMs: muted ? Date.now() + HOUR : null }),
    });
    renderWithQuery(<SoundProbe />);
    expect(await screen.findByText("probe:unmuted")).toBeTruthy();

    muted = true;
    await emitUntil(STATUS_EVENT, statusSnapshot(), () => {
      expect(screen.getByText("probe:muted")).toBeTruthy();
    });
    expect(callsOf("sound_settings_get").length).toBeGreaterThanOrEqual(2);
    // The status snapshot itself goes straight into the cache; the page is unchanged.
    expect(useNav.getState().page).toBe("status");
  });

  it("navigate_pending_on_ready: a cold start into Bildirimler also refetches the sound settings", async () => {
    let muted = false;
    let release: () => void = () => {};
    const replied = new Promise<void>((resolve) => {
      release = resolve;
    });
    setupIpc({
      sound_settings_get: () => sound({ mutedUntilMs: muted ? Date.now() + HOUR : null }),
      // The shell answers only once the probe has loaded, so the invalidation is what refetches.
      ui_ready: async () => {
        await replied;
        muted = true;
        return { route: "settings", section: "notifications" };
      },
    });
    renderWithQuery(
      <>
        <SoundProbe />
        <App />
      </>,
    );
    expect(await screen.findByText("probe:unmuted")).toBeTruthy();
    expect(callsOf("sound_settings_get")).toHaveLength(1);

    release();
    expect(await screen.findByText("probe:muted")).toBeTruthy();
    expect(callsOf("sound_settings_get").length).toBeGreaterThanOrEqual(2);
    expect(useNav.getState()).toMatchObject({ page: "settings", section: "notifications" });
  });
});
