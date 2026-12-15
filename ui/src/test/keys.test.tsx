// Ayarlar → Anahtarlar (plan 01-12, SHELL-07, D-15..D-17). The IPC fake stands in for the
// Rust vault; no test value here looks like a real credential (assembled at runtime).
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, describe, expect, it } from "vitest";
import type { SecretMeta, SecretTestResult } from "../bindings";
import { KeysSection } from "../routes/settings/KeysSection";
import { callsOf, type IpcHandler, setupIpc } from "./mockIpc";

afterEach(cleanup);

const SAMPLE_VALUE = ["sk-", "ant-", "api03-", "X".repeat(24), "a1b2"].join("");

const SAVED: SecretMeta = {
  id: "01JTESTSECRET0000000000000",
  name: "test",
  maskedHint: "sk-••••a1b2",
  updatedAtMs: Date.now() - 3 * 60_000,
};

type Deferred<T> = { promise: Promise<T>; resolve: (value: T) => void };

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

function renderKeys(overrides: Record<string, IpcHandler> = {}) {
  let list: SecretMeta[] = [];
  setupIpc({
    vault_status: () => "Unlocked",
    secrets_list: () => list,
    secrets_set: (args) => {
      const meta: SecretMeta = {
        id: "01JNEWSECRET00000000000000",
        name: String(args.name),
        maskedHint: "sk-ant-••••a1b2",
        updatedAtMs: Date.now(),
      };
      list = [meta];
      return meta;
    },
    ...overrides,
  });
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  const view = render(
    <StrictMode>
      <QueryClientProvider client={client}>
        <KeysSection />
      </QueryClientProvider>
    </StrictMode>,
  );
  return { client, view };
}

function nameInput() {
  return screen.getByLabelText("Ad") as HTMLInputElement;
}

function valueInput() {
  return screen.getByLabelText("Değer") as HTMLInputElement;
}

function fillForm(name: string, value: string) {
  fireEvent.change(nameInput(), { target: { value: name } });
  fireEvent.change(valueInput(), { target: { value } });
}

function cacheDump(client: QueryClient): string {
  const queries = client
    .getQueryCache()
    .getAll()
    .map((q) => [q.queryKey, q.state]);
  const mutations = client
    .getMutationCache()
    .getAll()
    .map((m) => m.state);
  return JSON.stringify({ queries, mutations });
}

async function findRow(name: string): Promise<HTMLElement> {
  const label = await screen.findByText(name);
  const row = label.closest("li");
  if (!row) throw new Error(`row for ${name} not found`);
  return row;
}

describe("Ayarlar → Anahtarlar", () => {
  it("lists saved keys with the masked hint and row actions", async () => {
    renderKeys({ secrets_list: () => [SAVED] });
    const row = await findRow("test");
    expect(within(row).getByText("sk-••••a1b2")).toBeTruthy();
    expect(within(row).getByRole("button", { name: "Değiştir" })).toBeTruthy();
    expect(within(row).getByRole("button", { name: "Sil" })).toBeTruthy();
    expect(within(row).getByRole("button", { name: "Test et" })).toBeTruthy();
    expect(within(row).getByText(/Güncellendi:/)).toBeTruthy();
  });

  it("shows the empty state when nothing is saved", async () => {
    renderKeys();
    expect(await screen.findByText("Henüz kayıtlı anahtar yok.")).toBeTruthy();
  });

  it("renders the value field as a password input without autocomplete", () => {
    renderKeys();
    const input = valueInput();
    expect(input.type).toBe("password");
    expect(input.getAttribute("autocomplete")).toBe("off");
    expect(input.getAttribute("spellcheck")).toBe("false");
  });

  it("tests a valid key first, then saves it and clears the value", async () => {
    const pending = deferred<SecretTestResult>();
    renderKeys({ secrets_test: () => pending.promise });
    fillForm("anthropic", SAMPLE_VALUE);
    fireEvent.click(screen.getByRole("button", { name: "Kaydet" }));

    expect(await screen.findByText("Test ediliyor…")).toBeTruthy();
    expect(callsOf("secrets_test")).toHaveLength(1);
    expect(callsOf("secrets_test")[0].args).toEqual({ value: SAMPLE_VALUE });
    expect(callsOf("secrets_set")).toHaveLength(0);
    expect((screen.getByRole("button", { name: "Kaydet" }) as HTMLButtonElement).disabled).toBe(
      true,
    );

    await act(async () => pending.resolve({ kind: "Valid", provider: "anthropic" }));

    await waitFor(() => expect(callsOf("secrets_set")).toHaveLength(1));
    expect(callsOf("secrets_set")[0].args).toEqual({ name: "anthropic", value: SAMPLE_VALUE });
    expect(await screen.findByText("Anahtar geçerli (Anthropic)")).toBeTruthy();
    expect(await screen.findByText("Anahtar kaydedildi")).toBeTruthy();
    expect(valueInput().value).toBe("");
  });

  it("saves a key whose provider is not recognised after noting the skipped test", async () => {
    renderKeys({ secrets_test: () => ({ kind: "NotTestable" }) });
    fillForm("custom", "ornek-deger-1234567890");
    fireEvent.click(screen.getByRole("button", { name: "Kaydet" }));

    expect(
      await screen.findByText("Bu anahtarın sağlayıcısı tanınmadı; test atlandı."),
    ).toBeTruthy();
    await waitFor(() => expect(callsOf("secrets_set")).toHaveLength(1));
    expect(await screen.findByText("Anahtar kaydedildi")).toBeTruthy();
  });

  it("warns about an invalid key and saves only after Yine de kaydet", async () => {
    renderKeys({ secrets_test: () => ({ kind: "Invalid", provider: "anthropic" }) });
    fillForm("anthropic", SAMPLE_VALUE);
    fireEvent.click(screen.getByRole("button", { name: "Kaydet" }));

    expect(
      await screen.findByText("Anahtar geçersiz: Anthropic bu anahtarı reddetti"),
    ).toBeTruthy();
    expect(callsOf("secrets_set")).toHaveLength(0);

    fireEvent.click(screen.getByRole("button", { name: "Yine de kaydet" }));
    await waitFor(() => expect(callsOf("secrets_set")).toHaveLength(1));
    expect(callsOf("secrets_set")[0].args).toEqual({ name: "anthropic", value: SAMPLE_VALUE });
    expect(await screen.findByText("Anahtar kaydedildi")).toBeTruthy();
    expect(valueInput().value).toBe("");
  });

  it("Vazgeç after a warning clears the value without saving", async () => {
    renderKeys({ secrets_test: () => ({ kind: "Invalid", provider: "anthropic" }) });
    fillForm("anthropic", SAMPLE_VALUE);
    fireEvent.click(screen.getByRole("button", { name: "Kaydet" }));
    await screen.findByText("Anahtar geçersiz: Anthropic bu anahtarı reddetti");

    fireEvent.click(screen.getByRole("button", { name: "Vazgeç" }));
    expect(valueInput().value).toBe("");
    expect(screen.queryByRole("button", { name: "Yine de kaydet" })).toBeNull();
    expect(callsOf("secrets_set")).toHaveLength(0);
  });

  it("warns when the provider is unreachable and waits for an explicit save", async () => {
    renderKeys({
      secrets_test: () => ({ kind: "Unreachable", provider: "gemini", httpStatus: 503 }),
    });
    fillForm("gemini", "ornek-gemini-deger-123456");
    fireEvent.click(screen.getByRole("button", { name: "Kaydet" }));

    expect(
      await screen.findByText("Test yapılamadı: Google Gemini şu an yanıt vermiyor"),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "Yine de kaydet" })).toBeTruthy();
    expect(callsOf("secrets_set")).toHaveLength(0);

    fireEvent.click(screen.getByRole("button", { name: "Yine de kaydet" }));
    await waitFor(() => expect(callsOf("secrets_set")).toHaveLength(1));
  });

  it("rejects an empty name or value before calling the shell", async () => {
    renderKeys();
    fillForm("", SAMPLE_VALUE);
    fireEvent.click(screen.getByRole("button", { name: "Kaydet" }));
    expect(
      await screen.findByText("Ad 1–64 karakter olmalı ve kontrol karakteri içermemeli"),
    ).toBeTruthy();

    fillForm("ad", "   ");
    fireEvent.click(screen.getByRole("button", { name: "Kaydet" }));
    expect(await screen.findByText("Değer boş olamaz ve 8 KB'ı geçemez")).toBeTruthy();
    expect(callsOf("secrets_test")).toHaveLength(0);
    expect(callsOf("secrets_set")).toHaveLength(0);
  });

  it("tests a saved key by id without asking for its value", async () => {
    renderKeys({
      secrets_list: () => [SAVED],
      secrets_test_saved: () => ({ kind: "Valid", provider: "anthropic" }),
    });
    const row = await findRow("test");
    expect(within(row).queryByLabelText("Değer")).toBeNull();

    fireEvent.click(within(row).getByRole("button", { name: "Test et" }));
    await waitFor(() => expect(callsOf("secrets_test_saved")).toHaveLength(1));
    expect(callsOf("secrets_test_saved")[0].args).toEqual({ id: SAVED.id });
    expect(callsOf("secrets_test")).toHaveLength(0);
    expect(await within(row).findByText("Anahtar geçerli (Anthropic)")).toBeTruthy();
  });

  it("Değiştir prefills the name and leaves the value empty", async () => {
    renderKeys({ secrets_list: () => [SAVED] });
    const row = await findRow("test");
    fireEvent.click(within(row).getByRole("button", { name: "Değiştir" }));
    expect(nameInput().value).toBe("test");
    expect(valueInput().value).toBe("");
  });

  it("deletes directly without an extra confirmation and refetches the list", async () => {
    let list = [SAVED];
    renderKeys({
      secrets_list: () => list,
      secrets_delete: () => {
        list = [];
        return null;
      },
    });
    const row = await findRow("test");
    const listCallsBefore = callsOf("secrets_list").length;

    fireEvent.click(within(row).getByRole("button", { name: "Sil" }));
    await waitFor(() => expect(callsOf("secrets_delete")).toHaveLength(1));
    expect(callsOf("secrets_delete")[0].args).toEqual({ id: SAVED.id });
    await waitFor(() => expect(callsOf("secrets_list").length).toBeGreaterThan(listCallsBefore));
    expect(await screen.findByText("Henüz kayıtlı anahtar yok.")).toBeTruthy();
    expect(await screen.findByText("Anahtar silindi")).toBeTruthy();
  });

  it("never puts the typed value into the React Query cache", async () => {
    const { client } = renderKeys({
      secrets_test: (args) =>
        String(args.value).endsWith("a1b2")
          ? { kind: "Valid", provider: "anthropic" }
          : { kind: "Invalid", provider: "anthropic" },
    });

    fillForm("anthropic", SAMPLE_VALUE);
    fireEvent.click(screen.getByRole("button", { name: "Kaydet" }));
    await screen.findByText("Anahtar kaydedildi");
    await waitFor(() => expect(cacheDump(client)).toContain("anthropic"));
    expect(cacheDump(client)).not.toContain(SAMPLE_VALUE);

    const second = `${SAMPLE_VALUE}zz`;
    fillForm("anthropic", second);
    fireEvent.click(screen.getByRole("button", { name: "Kaydet" }));
    fireEvent.click(await screen.findByRole("button", { name: "Yine de kaydet" }));
    await waitFor(() => expect(callsOf("secrets_set")).toHaveLength(2));
    await waitFor(() => expect(valueInput().value).toBe(""));
    expect(cacheDump(client)).not.toContain(second);
    expect(cacheDump(client)).not.toContain(SAMPLE_VALUE);
  });

  it("shows a vault-lost banner and resets the vault only after confirmation", async () => {
    let status = "KeyLost";
    renderKeys({
      vault_status: () => status,
      vault_reset: () => {
        status = "Unlocked";
        return "Unlocked";
      },
    });
    expect(
      await screen.findByText(
        "Kasa anahtarı bulunamadı; kayıtlı anahtarları yeniden girmeniz gerekiyor.",
      ),
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Kasayı sıfırla" }));
    expect(screen.getByText("Tüm kayıtlı anahtarlar silinecek. Devam edilsin mi?")).toBeTruthy();
    expect(callsOf("vault_reset")).toHaveLength(0);

    fireEvent.click(screen.getByRole("button", { name: "Evet" }));
    await waitFor(() => expect(callsOf("vault_reset")).toHaveLength(1));
    await waitFor(() =>
      expect(
        screen.queryByText(
          "Kasa anahtarı bulunamadı; kayıtlı anahtarları yeniden girmeniz gerekiyor.",
        ),
      ).toBeNull(),
    );
  });

  it("shows the unavailable banner without a reset action", async () => {
    renderKeys({ vault_status: () => "Unavailable" });
    expect(
      await screen.findByText("Windows Kimlik Bilgisi Yöneticisi'ne ulaşılamadı."),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Kasayı sıfırla" })).toBeNull();
  });
});
