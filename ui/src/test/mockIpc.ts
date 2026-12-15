// Shared IPC fake for component tests: stands in for the Rust shell (plan 01-09 commands)
// and the core window plugin, and records every call so tests can assert on them.
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { render } from "@testing-library/react";
import { createElement, type ReactElement, StrictMode } from "react";

export type IpcArgs = Record<string, unknown>;
export type IpcHandler = (args: IpcArgs) => unknown;
export type IpcCall = { cmd: string; args: IpcArgs };

/** Every IPC call made since the last `setupIpc()`, in order. */
export const ipcCalls: IpcCall[] = [];

const defaults: Record<string, IpcHandler> = {
  app_info: () => ({ version: "0.1.0", identifier: "com.mornfold.desktop", debug: true }),
  ui_ready: () => null,
  autostart_get: () => false,
  autostart_set: (args) => args.enabled,
  open_log_dir: () => null,
  vault_status: () => "Unlocked",
  secrets_list: () => [],
  status_get: () => ({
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
  }),
  sound_settings_get: () => ({
    enabled: true,
    strategy: "toastAudio",
    perSource: {},
    mutedUntilMs: null,
  }),
  notifications_mark_all_read: () => 0,
  notify_test: () => "test",
  "plugin:window|is_maximized": () => false,
};

/**
 * Installs the IPC fake. An override that throws a plain object (not an `Error`) becomes a
 * typed `{ status: "error" }` result in the tauri-specta bindings, like a Rust `Err(AppError)`.
 */
export function setupIpc(overrides: Record<string, IpcHandler> = {}): void {
  ipcCalls.length = 0;
  const handlers = { ...defaults, ...overrides };
  mockWindows("main");
  mockIPC(
    (cmd, payload) => {
      const args = (payload ?? {}) as IpcArgs;
      ipcCalls.push({ cmd, args });
      const handler = handlers[cmd];
      return handler ? handler(args) : null;
    },
    { shouldMockEvents: true },
  );
}

/** Calls of one command, e.g. `callsOf("autostart_set")`. */
export function callsOf(cmd: string): IpcCall[] {
  return ipcCalls.filter((call) => call.cmd === cmd);
}

/** Renders `ui` inside StrictMode and a fresh QueryClient (no retries, no shared cache). */
export function renderWithQuery(ui: ReactElement) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(
    createElement(StrictMode, null, createElement(QueryClientProvider, { client }, ui)),
  );
}
