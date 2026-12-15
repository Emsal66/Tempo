// Durum page (D-06, SHELL-06): live health, last check, catch-up evidence, pause controls and
// recent runs, updated from the StatusChanged event without polling.
import { emit } from "@tauri-apps/api/event";
import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { JobRunView, StatusSnapshot } from "../bindings";
import bindingsSource from "../bindings.ts?raw";
import { useStatusEvents } from "../lib/events";
import { StatusPage } from "../routes/StatusPage";
import { callsOf, renderWithQuery, setupIpc } from "./mockIpc";

afterEach(() => {
  vi.useRealTimers();
  cleanup();
});

const MINUTE = 60_000;

// The event name comes from the generated bindings, so a rename on the Rust side breaks this test.
const STATUS_EVENT = (() => {
  const match = bindingsSource.match(/statusChanged: makeEvent<StatusChanged>\("([^"]+)"\)/);
  if (!match) throw new Error("statusChanged event missing from bindings.ts");
  return match[1];
})();

function run(jobId: string, startedAtMs: number, catchUp: boolean): JobRunView {
  return {
    id: `${jobId}-${startedAtMs}`,
    jobId,
    scheduledForMs: startedAtMs - 10 * MINUTE,
    startedAtMs,
    finishedAtMs: startedAtMs + 100,
    status: "Ok",
    catchUp,
    error: null,
  };
}

function snapshot(overrides: Partial<StatusSnapshot> = {}): StatusSnapshot {
  const now = Date.now();
  return {
    version: "0.1.0",
    lastCheckAtMs: now - 3 * MINUTE,
    lastResumeAtMs: null,
    lastCatchUpCount: 0,
    health: "Ok",
    pause: null,
    update: { kind: "Idle" },
    vault: "Unlocked",
    unread: 0,
    recentRuns: [],
    ...overrides,
  };
}

/** StatusPage plus the app-level event subscription, as mounted by App.tsx. */
function LiveStatus() {
  useStatusEvents();
  return <StatusPage />;
}

describe("Durum", () => {
  it("status_renders_snapshot: health, last check, catch-up count and runs", async () => {
    const now = Date.now();
    setupIpc({
      status_get: () =>
        snapshot({
          lastResumeAtMs: now - 10 * MINUTE,
          lastCatchUpCount: 2,
          recentRuns: [
            run("heartbeat", now - 10 * MINUTE, true),
            run("demo_check", now - 10 * MINUTE, true),
          ],
        }),
    });
    renderWithQuery(<StatusPage />);

    expect(await screen.findByText("Her şey yolunda")).toBeTruthy();
    expect(screen.getByText("3 dakika önce")).toBeTruthy();
    expect(screen.getByText("10 dakika önce")).toBeTruthy();
    expect(screen.getByText("Kaçırılan kontroller: 2 iş, sırayla çalıştı")).toBeTruthy();
    expect(screen.getByText("Sağlık kontrolü")).toBeTruthy();
    expect(screen.getByText("Örnek kontrol")).toBeTruthy();
    expect(screen.getAllByText("telafi")).toHaveLength(2);
    expect(screen.getAllByText("Başarılı")).toHaveLength(2);
  });

  it("status_pause_choices: Tümünü duraklat → Yarına kadar calls pause_set", async () => {
    setupIpc({ status_get: () => snapshot() });
    renderWithQuery(<StatusPage />);

    fireEvent.click(await screen.findByRole("button", { name: "Tümünü duraklat" }));
    expect(screen.getByRole("menuitem", { name: "1 saat" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "Ben açana kadar" })).toBeTruthy();
    fireEvent.click(screen.getByRole("menuitem", { name: "Yarına kadar" }));

    await waitFor(() => expect(callsOf("pause_set")).toHaveLength(1));
    expect(callsOf("pause_set")[0].args).toEqual({ choice: "UntilTomorrow" });
  });

  it("status_pause_choices: the returned snapshot replaces the page state", async () => {
    const tomorrow = new Date();
    tomorrow.setHours(24, 0, 0, 0);
    setupIpc({
      status_get: () => snapshot(),
      pause_set: () =>
        snapshot({
          pause: { kind: "UntilTomorrow", sinceMs: Date.now(), untilMs: tomorrow.getTime() },
        }),
    });
    renderWithQuery(<StatusPage />);

    fireEvent.click(await screen.findByRole("button", { name: "Tümünü duraklat" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Yarına kadar" }));

    expect(await screen.findByText("Duraklatıldı · devam: yarın 00:00")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Devam et" })).toBeTruthy();
  });

  it("status_resume: an indefinite pause shows its label and Devam et calls pause_resume", async () => {
    setupIpc({
      status_get: () =>
        snapshot({ pause: { kind: "Indefinite", sinceMs: Date.now() - MINUTE, untilMs: null } }),
      pause_resume: () => snapshot(),
    });
    renderWithQuery(<StatusPage />);

    expect(await screen.findByText("Duraklatıldı · siz açana kadar")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Tümünü duraklat" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Devam et" }));

    await waitFor(() => expect(callsOf("pause_resume")).toHaveLength(1));
    expect(await screen.findByRole("button", { name: "Tümünü duraklat" })).toBeTruthy();
  });

  it("status_live_update: a StatusChanged event updates the page without another status_get", async () => {
    setupIpc({ status_get: () => snapshot() });
    renderWithQuery(<LiveStatus />);
    expect(await screen.findByText("Her şey yolunda")).toBeTruthy();

    // The listener registers asynchronously; re-emit until it has picked the event up.
    await waitFor(async () => {
      await act(async () => {
        await emit(STATUS_EVENT, snapshot({ health: "Error" }));
      });
      expect(screen.getByText("Arka plan kontrolleri durdu")).toBeTruthy();
    });
    expect(callsOf("status_get")).toHaveLength(1);
  });

  it("status_never: no check yet", async () => {
    setupIpc({ status_get: () => snapshot({ lastCheckAtMs: null }) });
    renderWithQuery(<StatusPage />);
    expect(await screen.findByText("Henüz kontrol yapılmadı")).toBeTruthy();
    expect(screen.getByText("Henüz çalışma yok")).toBeTruthy();
  });

  it("status_degraded: failed and timed-out runs are labelled", async () => {
    const now = Date.now();
    setupIpc({
      status_get: () =>
        snapshot({
          health: "Degraded",
          recentRuns: [
            { ...run("demo_check", now - MINUTE, false), status: "Failed", error: "boom" },
            { ...run("heartbeat", now - 2 * MINUTE, false), status: "TimedOut" },
          ],
        }),
    });
    renderWithQuery(<StatusPage />);
    expect(await screen.findByText("Bazı kontroller başarısız")).toBeTruthy();
    expect(screen.getByText("Başarısız")).toBeTruthy();
    expect(screen.getByText("Zaman aşımı")).toBeTruthy();
    expect(screen.queryByText("telafi")).toBeNull();
  });

  it("status_display_tick: the relative label advances with time and makes no IPC call", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const lastCheckAtMs = Date.now() - 3 * MINUTE;
    setupIpc({ status_get: () => snapshot({ lastCheckAtMs }) });
    renderWithQuery(<StatusPage />);
    expect(await screen.findByText("3 dakika önce")).toBeTruthy();

    act(() => {
      vi.advanceTimersByTime(60_000);
    });

    expect(await screen.findByText("4 dakika önce")).toBeTruthy();
    expect(callsOf("status_get")).toHaveLength(1);
  });
});
