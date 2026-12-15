import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import App, { resetUiReadyGuard } from "../App";
import { useNav } from "../state/nav";
import { callsOf, ipcCalls, renderWithQuery, setupIpc } from "./mockIpc";

beforeEach(() => {
  setupIpc();
  resetUiReadyGuard();
  useNav.setState({ page: "status", section: null });
});

afterEach(cleanup);

describe("App layout", () => {
  it("calls ui_ready exactly once, even across StrictMode and remounts", async () => {
    const first = renderWithQuery(<App />);
    await waitFor(() => expect(callsOf("ui_ready")).toHaveLength(1));
    first.unmount();

    renderWithQuery(<App />);
    await screen.findByText("0.1.0");
    expect(callsOf("ui_ready")).toHaveLength(1);
  });

  it("renders a draggable custom title bar whose close button only closes the window", async () => {
    renderWithQuery(<App />);
    const bar = screen.getByRole("banner");
    expect(bar.hasAttribute("data-tauri-drag-region")).toBe(true);
    expect(screen.getByText("Mornfold")).toBeTruthy();

    expect(screen.getByRole("button", { name: "Küçült" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Büyüt" })).toBeTruthy();
    const close = screen.getByRole("button", { name: "Kapat" });

    fireEvent.click(close);
    await waitFor(() => expect(callsOf("plugin:window|close")).toHaveLength(1));
    expect(callsOf("plugin:window|close")[0].args).toMatchObject({ label: "main" });
    // The shell turns the close request into a silent hide (D-14); the UI never asks to exit.
    expect(ipcCalls.map((call) => call.cmd).filter((cmd) => /exit|quit/i.test(cmd))).toEqual([]);
  });

  it("minimises and toggles maximise through the window API", async () => {
    renderWithQuery(<App />);
    fireEvent.click(screen.getByRole("button", { name: "Küçült" }));
    fireEvent.click(screen.getByRole("button", { name: "Büyüt" }));
    await waitFor(() => {
      expect(callsOf("plugin:window|minimize")).toHaveLength(1);
      expect(callsOf("plugin:window|toggle_maximize")).toHaveLength(1);
    });
  });

  it("starts on Durum and navigates to Ayarlar", async () => {
    renderWithQuery(<App />);
    const status = screen.getByRole("button", { name: "Durum" });
    const settings = screen.getByRole("button", { name: "Ayarlar" });
    expect(status.getAttribute("aria-current")).toBe("page");
    expect(settings.getAttribute("aria-current")).toBeNull();

    act(() => {
      fireEvent.click(settings);
    });
    expect(await screen.findByRole("heading", { level: 1, name: "Ayarlar" })).toBeTruthy();
    expect(settings.getAttribute("aria-current")).toBe("page");
    expect(status.getAttribute("aria-current")).toBeNull();
  });

  it("shows the installed version from app_info on Durum", async () => {
    renderWithQuery(<App />);
    expect(await screen.findByText("Sürüm")).toBeTruthy();
    expect(await screen.findByText("0.1.0")).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Sistem durumu" })).toBeTruthy();
  });
});
