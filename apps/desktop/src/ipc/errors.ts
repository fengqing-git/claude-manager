import { type ApiError, ERROR_CODES, type ErrorCode } from './types';

/** A failed daemon call. Thrown by `DaemonClient.call` so queries and mutations see it. */
export class DaemonError extends Error {
  readonly apiError: ApiError;

  constructor(apiError: ApiError) {
    super(`${apiError.code}: ${apiError.message}`);
    this.name = 'DaemonError';
    this.apiError = apiError;
  }
}

const errorCodes: ReadonlySet<string> = new Set(ERROR_CODES);

export function isErrorCode(value: unknown): value is ErrorCode {
  return typeof value === 'string' && errorCodes.has(value);
}

export function isApiError(value: unknown): value is ApiError {
  if (typeof value !== 'object' || value === null) return false;
  const candidate = value as Partial<ApiError>;
  return isErrorCode(candidate.code) && typeof candidate.message === 'string';
}

/** Turns anything thrown into an `ApiError`; unknown failures become `internal`. */
export function toApiError(error: unknown): ApiError {
  if (error instanceof DaemonError) return error.apiError;
  if (isApiError(error)) return error;
  const message = error instanceof Error ? error.message : String(error);
  return { code: 'internal', message };
}

export function apiError(
  code: ErrorCode,
  message: string,
  params?: Record<string, string>,
): ApiError {
  return params ? { code, message, params } : { code, message };
}
