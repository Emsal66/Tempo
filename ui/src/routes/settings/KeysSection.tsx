import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { FlaskConical, KeyRound, Pencil, Trash2 } from "lucide-react";
import { type FormEvent, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type SecretMeta, type SecretTestResult, type VaultStatus } from "../../bindings";
import { Panel } from "../../components/Panel";
import { formatRelativeTr } from "../../i18n";
import { errorMessage, queryKeys, unwrap } from "../../lib/ipc";

// SHELL-07: the typed key value lives only in this component's `useState`. It is never put into
// React Query (no mutation variables: the commands are called directly), zustand, web storage or
// the URL, and it is cleared after a save, a cancel or on unmount. Nothing ever reads a value back.

/** Core limits (mornfold_core::vault): name 1–64 chars without control chars, value ≤ 8192 bytes. */
const MAX_NAME_CHARS = 64;
const MAX_VALUE_BYTES = 8192;

type Tone = "muted" | "ok" | "warn" | "error";
type Message = { tone: Tone; text: string };

const BUTTON =
  "inline-flex items-center gap-1.5 rounded-lg border border-black/[0.08] bg-white/60 px-2.5 py-1 text-[12.5px] font-medium text-neutral-700 transition-colors duration-150 hover:bg-white/90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#6D5DF5]/50 disabled:opacity-50 dark:border-white/[0.08] dark:bg-white/[0.05] dark:text-neutral-200 dark:hover:bg-white/[0.09]";
const PRIMARY =
  "inline-flex items-center gap-1.5 rounded-lg bg-[#6D5DF5] px-3 py-1.5 text-[12.5px] font-medium text-white shadow-sm transition-colors duration-150 hover:bg-[#5E4EE8] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#6D5DF5]/50 disabled:opacity-50";
const INPUT =
  "w-full rounded-lg border border-black/[0.08] bg-white/70 px-3 py-1.5 text-[13px] text-neutral-900 placeholder:text-neutral-400 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#6D5DF5]/40 disabled:opacity-60 dark:border-white/[0.08] dark:bg-white/[0.05] dark:text-neutral-100";

const TONE_CLASS: Record<Tone, string> = {
  muted: "text-neutral-500 dark:text-neutral-400",
  ok: "text-[#0F7B3F] dark:text-[#6CCB8F]",
  warn: "text-[#9A5B00] dark:text-[#F2C46D]",
  error: "text-[#C42B1C] dark:text-[#FF99A4]",
};

type T = ReturnType<typeof useTranslation>["t"];

/** Turkish message for a key test result (provider names from `providers.*`). */
function resultMessage(t: T, result: SecretTestResult): Message {
  switch (result.kind) {
    case "NotTestable":
      return { tone: "muted", text: t("settings.keys.notTestable") };
    case "Valid":
      return {
        tone: "ok",
        text: t("settings.keys.valid", { provider: t(`providers.${result.provider}`) }),
      };
    case "Invalid":
      return {
        tone: "warn",
        text: t("settings.keys.invalid", { provider: t(`providers.${result.provider}`) }),
      };
    case "Unreachable":
      return {
        tone: "warn",
        text: t("settings.keys.unreachable", { provider: t(`providers.${result.provider}`) }),
      };
  }
}

function isNameValid(name: string): boolean {
  const trimmed = name.trim();
  const chars = [...trimmed];
  if (chars.length === 0 || chars.length > MAX_NAME_CHARS) return false;
  return chars.every((c) => {
    const code = c.codePointAt(0) ?? 0;
    return !(code < 0x20 || (code >= 0x7f && code <= 0x9f));
  });
}

function isValueValid(value: string): boolean {
  const trimmed = value.trim();
  return trimmed.length > 0 && new TextEncoder().encode(trimmed).length <= MAX_VALUE_BYTES;
}

function MessageLine({ message }: { message: Message | null }) {
  if (!message) return null;
  return (
    <p
      role={message.tone === "warn" || message.tone === "error" ? "alert" : "status"}
      className={`text-[12px] ${TONE_CLASS[message.tone]}`}
    >
      {message.text}
    </p>
  );
}

/** Ayarlar → Anahtarlar: masked list, test-then-save form and vault recovery (D-15..D-18). */
export function KeysSection() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const [notice, setNotice] = useState<Message | null>(null);
  const [prefill, setPrefill] = useState<{ name: string; nonce: number } | null>(null);

  const vault = useQuery({
    queryKey: queryKeys.vault,
    queryFn: async () => unwrap(await commands.vaultStatus()),
  });
  const secrets = useQuery({
    queryKey: queryKeys.secrets,
    queryFn: async () => unwrap(await commands.secretsList()),
  });

  const remove = useMutation({
    mutationFn: async (id: string) => unwrap(await commands.secretsDelete(id)),
    onMutate: () => setNotice(null),
    onSuccess: () => setNotice({ tone: "muted", text: t("settings.keys.deleted") }),
    onError: (err) =>
      setNotice({ tone: "error", text: t("errors.generic", { message: errorMessage(err) }) }),
    onSettled: () => queryClient.invalidateQueries({ queryKey: queryKeys.secrets }),
    gcTime: 0,
  });

  const locked = vault.data !== undefined && vault.data !== "Unlocked";
  const list = secrets.data ?? [];

  return (
    <Panel title={t("settings.keys.title")}>
      <div className="flex flex-col gap-4">
        {vault.data && vault.data !== "Unlocked" ? <VaultBanner status={vault.data} /> : null}

        {secrets.isSuccess && list.length === 0 ? (
          <p className="text-[12.5px] text-neutral-500 dark:text-neutral-400">
            {t("settings.keys.empty")}
          </p>
        ) : null}
        {list.length > 0 ? (
          <ul className="flex flex-col divide-y divide-black/[0.06] rounded-lg border border-black/[0.06] dark:divide-white/[0.06] dark:border-white/[0.06]">
            {list.map((meta) => (
              <KeyRow
                key={meta.id}
                meta={meta}
                locked={locked}
                deleting={remove.isPending && remove.variables === meta.id}
                onChange={() => setPrefill({ name: meta.name, nonce: Date.now() })}
                onDelete={() => remove.mutate(meta.id)}
              />
            ))}
          </ul>
        ) : null}
        <MessageLine message={notice} />

        <KeyForm
          key={prefill?.nonce ?? 0}
          initialName={prefill?.name ?? ""}
          focusValue={prefill !== null}
          disabled={locked}
        />
      </div>
    </Panel>
  );
}

type KeyRowProps = {
  meta: SecretMeta;
  locked: boolean;
  deleting: boolean;
  onChange: () => void;
  onDelete: () => void;
};

/** One saved key: name, masked hint, last update and Değiştir / Sil / Test et. */
function KeyRow({ meta, locked, deleting, onChange, onDelete }: KeyRowProps) {
  const { t } = useTranslation();
  const [testing, setTesting] = useState(false);
  const [result, setResult] = useState<Message | null>(null);

  // D-17 "Test et": the stored key is decrypted and tested inside core; only the result returns.
  async function testSaved() {
    setTesting(true);
    setResult({ tone: "muted", text: t("settings.keys.testing") });
    try {
      setResult(resultMessage(t, unwrap(await commands.secretsTestSaved(meta.id))));
    } catch (err) {
      setResult({ tone: "error", text: t("errors.generic", { message: errorMessage(err) }) });
    } finally {
      setTesting(false);
    }
  }

  return (
    <li className="flex flex-col gap-1.5 px-3.5 py-3">
      <div className="flex items-center justify-between gap-4">
        <div className="flex min-w-0 items-center gap-3">
          <KeyRound
            size={15}
            strokeWidth={1.5}
            aria-hidden="true"
            className="shrink-0 text-neutral-400"
          />
          <div className="flex min-w-0 flex-col">
            <span className="truncate text-[13px] font-medium">{meta.name}</span>
            <span className="flex flex-wrap items-baseline gap-x-2 text-[11.5px] text-neutral-500 dark:text-neutral-400">
              <span className="font-mono tracking-tight">{meta.maskedHint}</span>
              <span>
                {t("settings.keys.updated", {
                  when: formatRelativeTr(meta.updatedAtMs, Date.now()),
                })}
              </span>
            </span>
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
          <button type="button" className={BUTTON} onClick={onChange} disabled={locked}>
            <Pencil size={13} strokeWidth={1.5} aria-hidden="true" />
            {t("settings.keys.change")}
          </button>
          <button type="button" className={BUTTON} onClick={onDelete} disabled={deleting}>
            <Trash2 size={13} strokeWidth={1.5} aria-hidden="true" />
            {t("settings.keys.delete")}
          </button>
          <button
            type="button"
            className={BUTTON}
            onClick={() => void testSaved()}
            disabled={testing || locked}
          >
            <FlaskConical size={13} strokeWidth={1.5} aria-hidden="true" />
            {t("settings.keys.test")}
          </button>
        </div>
      </div>
      <MessageLine message={result} />
    </li>
  );
}

type KeyFormProps = { initialName: string; focusValue: boolean; disabled: boolean };

type Phase = "idle" | "busy" | "confirm";

/** Add / change form with the D-17 test-then-save flow. */
function KeyForm({ initialName, focusValue, disabled }: KeyFormProps) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const nameId = useId();
  const valueId = useId();
  const valueRef = useRef<HTMLInputElement | null>(null);
  const [name, setName] = useState(initialName);
  const [value, setValue] = useState("");
  const [phase, setPhase] = useState<Phase>("idle");
  const [testMessage, setTestMessage] = useState<Message | null>(null);
  const [savedMessage, setSavedMessage] = useState<Message | null>(null);

  const busy = phase === "busy";

  // Değiştir: move the caret straight to the (empty) value field.
  useEffect(() => {
    if (focusValue) valueRef.current?.focus();
  }, [focusValue]);

  async function save() {
    setPhase("busy");
    try {
      unwrap(await commands.secretsSet(name, value));
      setValue("");
      setName("");
      setSavedMessage({ tone: "ok", text: t("settings.keys.saved") });
      setPhase("idle");
    } catch (err) {
      setSavedMessage({ tone: "error", text: t("errors.generic", { message: errorMessage(err) }) });
      setPhase("idle");
    } finally {
      await queryClient.invalidateQueries({ queryKey: queryKeys.secrets });
    }
  }

  async function onSubmit(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
    setSavedMessage(null);
    if (!isNameValid(name)) {
      setTestMessage({ tone: "error", text: t("settings.keys.nameInvalid") });
      return;
    }
    if (!isValueValid(value)) {
      setTestMessage({ tone: "error", text: t("settings.keys.valueInvalid") });
      return;
    }

    setPhase("busy");
    setTestMessage({ tone: "muted", text: t("settings.keys.testing") });
    let result: SecretTestResult;
    try {
      result = unwrap(await commands.secretsTest(value));
    } catch (err) {
      setTestMessage({ tone: "error", text: t("errors.generic", { message: errorMessage(err) }) });
      setPhase("idle");
      return;
    }
    setTestMessage(resultMessage(t, result));
    if (result.kind === "Valid" || result.kind === "NotTestable") {
      await save();
    } else {
      // Invalid / Unreachable: never save without the user's explicit override.
      setPhase("confirm");
    }
  }

  function cancel() {
    setValue("");
    setTestMessage(null);
    setSavedMessage(null);
    setPhase("idle");
  }

  return (
    <form
      onSubmit={(event) => void onSubmit(event)}
      className="flex flex-col gap-3 rounded-lg border border-black/[0.06] bg-white/30 p-3.5 dark:border-white/[0.06] dark:bg-white/[0.02]"
      autoComplete="off"
    >
      <h3 className="text-[13px] font-medium text-neutral-800 dark:text-neutral-200">
        {t("settings.keys.add")}
      </h3>
      <div className="grid grid-cols-1 gap-3 sm:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]">
        <label htmlFor={nameId} className="flex flex-col gap-1">
          <span className="text-[12px] text-neutral-500 dark:text-neutral-400">
            {t("settings.keys.name")}
          </span>
          <input
            id={nameId}
            type="text"
            className={INPUT}
            value={name}
            maxLength={MAX_NAME_CHARS * 2}
            onChange={(event) => setName(event.target.value)}
            disabled={disabled || busy || phase === "confirm"}
            autoComplete="off"
            spellCheck={false}
          />
        </label>
        <label htmlFor={valueId} className="flex flex-col gap-1">
          <span className="text-[12px] text-neutral-500 dark:text-neutral-400">
            {t("settings.keys.value")}
          </span>
          <input
            id={valueId}
            ref={valueRef}
            type="password"
            className={`${INPUT} font-mono`}
            value={value}
            onChange={(event) => setValue(event.target.value)}
            disabled={disabled || busy || phase === "confirm"}
            autoComplete="off"
            spellCheck={false}
            autoCorrect="off"
            autoCapitalize="off"
          />
        </label>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        {phase === "confirm" ? (
          <>
            <button type="button" className={BUTTON} onClick={() => void save()}>
              {t("settings.keys.saveAnyway")}
            </button>
            <button type="button" className={BUTTON} onClick={cancel}>
              {t("settings.keys.cancel")}
            </button>
          </>
        ) : (
          <>
            <button type="submit" className={PRIMARY} disabled={disabled || busy}>
              {t("settings.keys.save")}
            </button>
            {name !== initialName || value !== "" || testMessage ? (
              <button type="button" className={BUTTON} onClick={cancel} disabled={busy}>
                {t("settings.keys.cancel")}
              </button>
            ) : null}
          </>
        )}
      </div>
      <MessageLine message={testMessage} />
      <MessageLine message={savedMessage} />
    </form>
  );
}

/** Banner for a vault that is not unlocked; KeyLost / KeyMismatch offer a guarded reset. */
function VaultBanner({ status }: { status: Exclude<VaultStatus, "Unlocked"> }) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const [confirming, setConfirming] = useState(false);

  const reset = useMutation({
    mutationFn: async () => unwrap(await commands.vaultReset()),
    onSuccess: (next) => {
      queryClient.setQueryData(queryKeys.vault, next);
      setConfirming(false);
    },
    onSettled: async () => {
      await queryClient.invalidateQueries({ queryKey: queryKeys.secrets });
      await queryClient.invalidateQueries({ queryKey: queryKeys.vault });
    },
  });

  const text =
    status === "KeyLost"
      ? t("vault.keyLost")
      : status === "KeyMismatch"
        ? t("vault.keyMismatch")
        : t("vault.unavailable");
  const canReset = status === "KeyLost" || status === "KeyMismatch";

  return (
    <div
      role="alert"
      className="flex flex-col gap-2.5 rounded-lg border border-[#C42B1C]/20 bg-[#C42B1C]/[0.06] px-3.5 py-3 text-[12.5px] text-[#8A1F14] dark:border-[#FF99A4]/20 dark:bg-[#FF99A4]/[0.07] dark:text-[#FFC2C8]"
    >
      <p>{text}</p>
      {canReset && !confirming ? (
        <div>
          <button type="button" className={BUTTON} onClick={() => setConfirming(true)}>
            {t("vault.reset")}
          </button>
        </div>
      ) : null}
      {canReset && confirming ? (
        <div role="alertdialog" aria-modal="false" className="flex flex-col gap-2">
          <p className="font-medium">{t("vault.resetConfirm")}</p>
          <div className="flex items-center gap-2">
            <button
              type="button"
              className={BUTTON}
              onClick={() => reset.mutate()}
              disabled={reset.isPending}
            >
              {t("common.yes")}
            </button>
            <button
              type="button"
              className={BUTTON}
              onClick={() => setConfirming(false)}
              disabled={reset.isPending}
            >
              {t("common.no")}
            </button>
          </div>
        </div>
      ) : null}
      {reset.error ? <p>{t("errors.generic", { message: errorMessage(reset.error) })}</p> : null}
    </div>
  );
}
