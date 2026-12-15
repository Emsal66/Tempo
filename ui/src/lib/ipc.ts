import type { AppError } from "../bindings";

/** The tauri-specta result shape for commands that return `Result<T, AppError>`. */
export type IpcResult<T> = { status: "ok"; data: T } | { status: "error"; error: AppError };

/** A typed command failure, thrown by `unwrap` so React Query sees a normal rejection. */
export class IpcError extends Error {
  readonly kind: AppError["kind"];

  constructor(error: AppError) {
    super("message" in error ? error.message : error.kind);
    this.name = "IpcError";
    this.kind = error.kind;
  }
}

/** Returns the `data` of an ok result, or throws an `IpcError` for an error result. */
export function unwrap<T>(result: IpcResult<T>): T {
  if (result.status === "error") {
    throw new IpcError(result.error);
  }
  return result.data;
}

/** Human-readable message of any thrown value (for `errors.generic`). */
export function errorMessage(error: unknown): string {
  if (error instanceof Error) return error.message;
  return String(error);
}

/** React Query keys shared by every UI module (later plans reuse them). */
export const queryKeys = {
  appInfo: ["appInfo"],
  autostart: ["autostart"],
  status: ["status"],
  sound: ["sound"],
  secrets: ["secrets"],
  vault: ["vault"],
  update: ["update"],
} as const;
