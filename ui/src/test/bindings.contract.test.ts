// SHELL-07 contract over the generated tauri-specta bindings: the UI can never read a secret
// back. Reads ui/src/bindings.ts as text (Vite `?raw`; the same file CI regenerates and diffs).
import { describe, expect, it } from "vitest";
import source from "../bindings.ts?raw";

type Command = { name: string; params: string; returns: string };

/** Parses `name: (params) => typedError<Returns, AppError>(...)` entries of `commands`. */
function parseCommands(code: string): Command[] {
  const block = code.match(/export const commands = \{([\s\S]*?)\n\};/);
  if (!block) throw new Error("commands block not found in bindings.ts");
  const pattern = /^\s*(\w+): (?:async )?\(([^)]*)\)\s*=>\s*typedError<([\s\S]+?), AppError>/gm;
  return [...block[1].matchAll(pattern)].map((m) => ({
    name: m[1],
    params: m[2],
    returns: m[3].trim(),
  }));
}

/** Body of `export type Name = ...;` (up to the terminating semicolon at line end). */
function typeBody(code: string, name: string): string {
  const match = code.match(new RegExp(`export type ${name} = ([\\s\\S]*?);\\n`));
  if (!match) throw new Error(`type ${name} not found in bindings.ts`);
  return match[1];
}

function stripComments(code: string): string {
  return code.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`])\/\/.*$/gm, "$1");
}

/** Field names of an object-literal type body (`{ a: x, b: y }`), comments removed. */
function fieldNames(body: string): string[] {
  return [...stripComments(body).matchAll(/(\w+)\s*:/g)].map((m) => m[1]);
}

const commands = parseCommands(source);

describe("bindings contract (SHELL-07)", () => {
  it("parses the generated command list", () => {
    const names = commands.map((c) => c.name);
    for (const expected of [
      "secretsList",
      "secretsSet",
      "secretsDelete",
      "secretsTest",
      "secretsTestSaved",
      "vaultStatus",
      "vaultReset",
    ]) {
      expect(names).toContain(expected);
    }
  });

  it("has no command whose name suggests reading a secret", () => {
    const forbidden = /reveal|decrypt|export|plaintext|getSecret|secretsGet|secretValue/i;
    expect(commands.filter((c) => forbidden.test(c.name)).map((c) => c.name)).toEqual([]);
  });

  it("returns only metadata, test results or vault status from secrets/vault commands", () => {
    const allowed = new Set([
      "SecretMeta",
      "SecretMeta[]",
      "null",
      "SecretTestResult",
      "VaultStatus",
    ]);
    const offenders = commands
      .filter((c) => /^(secrets|vault)/.test(c.name))
      .filter((c) => !allowed.has(c.returns))
      .map((c) => `${c.name}: ${c.returns}`);
    expect(offenders).toEqual([]);
  });

  it("exposes SecretMeta with exactly id, name, maskedHint, updatedAtMs", () => {
    expect(fieldNames(typeBody(source, "SecretMeta")).sort()).toEqual(
      ["id", "maskedHint", "name", "updatedAtMs"].sort(),
    );
  });

  it("gives SecretTestResult no fields besides kind, provider, httpStatus", () => {
    const fields = new Set(fieldNames(typeBody(source, "SecretTestResult")));
    expect([...fields].filter((f) => !["kind", "provider", "httpStatus"].includes(f))).toEqual([]);
  });

  it("tests a saved key by id only", () => {
    const cmd = commands.find((c) => c.name === "secretsTestSaved");
    expect(cmd?.params).toBe("id: string");
  });

  it("uses the identifier `value` only in secretsSet and secretsTest parameters", () => {
    const withValue = commands.filter((c) => /\bvalue\b/.test(c.params)).map((c) => c.name);
    expect(withValue.sort()).toEqual(["secretsSet", "secretsTest"]);

    // Outside those two parameter lists (and their invoke payloads), `value` must not appear
    // anywhere in the generated types or command signatures.
    const commandsBlock = source.match(/export const commands = \{([\s\S]*?)\n\};/)?.[1] ?? "";
    const rest = stripComments(commandsBlock)
      .split("\n")
      .filter((line) => !/^\s*secrets(Set|Test):/.test(line))
      .join("\n");
    expect(rest).not.toMatch(/\bvalue\b/);

    const types = stripComments(
      source.split("/* Types */")[1]?.split("/* Tauri Specta runtime */")[0] ?? "",
    );
    expect(types).not.toMatch(/\bvalue\b/);
  });
});
