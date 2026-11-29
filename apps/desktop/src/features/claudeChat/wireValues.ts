// Checks every wire message shares: anything of the wrong shape or size reads as null.

export const MAX_TEXT_CHARS = 256 * 1024;
export const MAX_NAME_CHARS = 256;

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function text(value: unknown, limit = MAX_TEXT_CHARS): string | null {
  return typeof value === 'string' ? value.slice(0, limit) : null;
}

export function name(value: unknown): string | null {
  return typeof value === 'string' && value.length > 0 && value.length <= MAX_NAME_CHARS
    ? value
    : null;
}

export function number(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}
