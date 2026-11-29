import type { ApiError, ErrorCode } from '@/ipc/types';

/** Where an error is shown: beside the field it concerns, or above the button. */
export type ErrorField = 'email' | 'turnstile' | 'code' | 'form';

const FIELDS: Partial<Record<ErrorCode, ErrorField>> = {
  email_taken: 'email',
  email_not_registered: 'email',
  turnstile_failed: 'turnstile',
  email_code_invalid: 'code',
  email_code_expired: 'code',
  rate_limited: 'code',
};

const REQUEST_FIELDS: Record<string, ErrorField> = {
  email: 'email',
  code: 'code',
  turnstileToken: 'turnstile',
};

export function errorField(error: ApiError): ErrorField {
  if (error.code === 'invalid_request') return REQUEST_FIELDS[error.params?.field ?? ''] ?? 'form';
  return FIELDS[error.code] ?? 'form';
}

/** How long a rate limit lasts, in seconds; a minute when the server didn't say. */
export function retryAfter(error: ApiError): number {
  const seconds = Number(error.params?.retryAfter);
  return Number.isFinite(seconds) && seconds > 0 ? Math.min(Math.ceil(seconds), 3600) : 60;
}

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

/** Close enough to an address to ask the server; the server decides the rest. */
export function isEmail(text: string): boolean {
  const trimmed = text.trim();
  return trimmed.length <= 254 && EMAIL.test(trimmed);
}

/** Addresses compare without case or surrounding spaces. */
export function sameEmail(a: string, b: string): boolean {
  return a.trim().toLowerCase() === b.trim().toLowerCase();
}
