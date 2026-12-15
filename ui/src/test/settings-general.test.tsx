import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SettingsPage } from "../routes/SettingsPage";
import { useNav } from "../state/nav";
import { callsOf, renderWithQuery, setupIpc } from "./mockIpc";

const AUTOSTART = "Windows açılışında başlat";

beforeEach(() => {
  useNav.setState({ page: "settings", section: null });
});

afterEach(cleanup);

async function findAutostartSwitch(checked: "true" | "false") {
  const toggle = await screen.findByRole("switch", { name: AUTOSTART });
  await waitFor(() => expect(toggle.getAttribute("aria-checked")).toBe(checked));
  return toggle;
}

describe("Ayarlar → Genel", () => {
  it("renders the page heading and the Genel section", async () => {
    setupIpc();
    renderWithQuery(<SettingsPage />);
    expect(screen.getByRole("heading", { level: 1, name: "Ayarlar" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Genel" })).toBeTruthy();
    expect(screen.getByText("Açılışta pencere açılmaz, uygulama tepside bekler.")).toBeTruthy();
    expect(document.getElementById("general")).not.toBeNull();
  });

  it("reads the autostart state from autostart_get", async () => {
    setupIpc({ autostart_get: () => true });
    renderWithQuery(<SettingsPage />);
    await findAutostartSwitch("true");
    expect(callsOf("autostart_get").length).toBeGreaterThan(0);
  });

  it("toggles autostart through autostart_set and shows the returned value", async () => {
    setupIpc();
    renderWithQuery(<SettingsPage />);
    const toggle = await findAutostartSwitch("false");

    fireEvent.click(toggle);
    await waitFor(() => expect(callsOf("autostart_set")).toHaveLength(1));
    expect(callsOf("autostart_set")[0].args).toEqual({ enabled: true });
    await waitFor(() => expect(toggle.getAttribute("aria-checked")).toBe("true"));
  });

  it("shows the state the OS reports back, not the requested one", async () => {
    setupIpc({ autostart_set: () => false });
    renderWithQuery(<SettingsPage />);
    const toggle = await findAutostartSwitch("false");

    fireEvent.click(toggle);
    await waitFor(() => expect(callsOf("autostart_set")).toHaveLength(1));
    await waitFor(() => expect(toggle.getAttribute("aria-checked")).toBe("false"));
  });

  it("reverts the switch and shows an inline error when autostart_set fails", async () => {
    setupIpc({
      autostart_set: () => {
        throw { kind: "Platform", message: "Run anahtarı kilitli" };
      },
    });
    renderWithQuery(<SettingsPage />);
    const toggle = await findAutostartSwitch("false");

    fireEvent.click(toggle);
    expect(await screen.findByText("Bir şeyler ters gitti: Run anahtarı kilitli")).toBeTruthy();
    expect(toggle.getAttribute("aria-checked")).toBe("false");
  });

  it("opens the log folder", async () => {
    setupIpc();
    renderWithQuery(<SettingsPage />);
    fireEvent.click(screen.getByRole("button", { name: "Log klasörünü aç" }));
    await waitFor(() => expect(callsOf("open_log_dir")).toHaveLength(1));
  });

  it("scrolls the requested section into view", async () => {
    setupIpc();
    const scrollIntoView = vi.fn();
    Element.prototype.scrollIntoView = scrollIntoView;
    renderWithQuery(<SettingsPage />);

    act(() => {
      useNav.getState().goTo("settings", "general");
    });
    await waitFor(() => expect(scrollIntoView).toHaveBeenCalled());
    expect(scrollIntoView.mock.contexts[0]).toBe(document.getElementById("general"));
  });
});
