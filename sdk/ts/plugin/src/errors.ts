import type * as errors from "claude-manager:plugin/errors@1.0.0";

export type ErrorCode = errors.ErrorCode;

/** The app refused a call. */
export class ApiError extends Error {
  /** What kind of refusal: programs go by it, people read the message. */
  readonly code: ErrorCode;
  /** The app's own code, such as `instance_not_found`: the codes the docs of each call speak of. */
  readonly appCode: string | undefined;
  /** What the app's code leaves open, by name, such as `{ reason: "port_in_use" }`. */
  readonly params: Readonly<Record<string, string>>;
  /** How long to wait before trying again, when `code` is `rate-limited`. */
  readonly retryAfterMs: number | undefined;

  constructor(error: errors.ApiError) {
    super(error.message);
    this.name = "ApiError";
    this.code = error.code;
    this.appCode = error.appCode ?? undefined;
    this.params = Object.freeze(Object.fromEntries(error.params ?? []));
    this.retryAfterMs = error.retryAfterMs == null ? undefined : Number(error.retryAfterMs);
  }

  /** The ApiError that `error` carries, if it carries one; otherwise `error` as it is. */
  static from(error: unknown): unknown {
    if (error instanceof ApiError) {
      return error;
    }
    const payload = (error as { payload?: unknown } | null | undefined)?.payload;
    return isApiError(payload) ? new ApiError(payload) : error;
  }

  override toString(): string {
    return `${this.message} (${this.appCode === undefined ? this.code : `${this.code}, ${this.appCode}`})`;
  }
}

function isApiError(value: unknown): value is errors.ApiError {
  const error = value as Partial<errors.ApiError> | null | undefined;
  return typeof error?.code === "string" && typeof error.message === "string";
}
