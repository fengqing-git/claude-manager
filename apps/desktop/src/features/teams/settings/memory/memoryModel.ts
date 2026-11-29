// What may go into a team's memory (docs/role-teams.md〈安全〉): it reaches every member's
// instructions, so a line that looks like a key, a token or a password is refused. The daemon
// checks again; this says so while the person types.
import type { ApiError } from '@/ipc/types';
import { byteLength, MAX_TEAM_MEMORY_BYTES } from '../limits';

const SECRET_LINE =
  /-----BEGIN [A-Z ]*PRIVATE KEY-----|\b(?:sk-[A-Za-z0-9_-]{20,}|gh[pousr]_[A-Za-z0-9]{20,}|AKIA[0-9A-Z]{16})\b|password\s*[:=]\s*\S+/i;

/** The lines (1-based) that look like a secret, at most the first few. */
export function secretLines(text: string, most = 5): number[] {
  const found: number[] = [];
  const lines = text.split('\n');
  for (let index = 0; index < lines.length && found.length < most; index += 1) {
    if (SECRET_LINE.test(lines[index] ?? '')) found.push(index + 1);
  }
  return found;
}

/** The memory's size as its limit is set, in binary kilobytes, in the person's language. */
export function kibibytes(bytes: number, locale: string): string {
  const isSmall = bytes < 1024;
  return new Intl.NumberFormat(locale, {
    style: 'unit',
    unit: isSmall ? 'byte' : 'kilobyte',
    unitDisplay: 'short',
    maximumFractionDigits: 1,
  }).format(isSmall ? bytes : bytes / 1024);
}

export function memorySize(text: string): { bytes: number; isTooLarge: boolean } {
  const bytes = byteLength(text);
  return { bytes, isTooLarge: bytes > MAX_TEAM_MEMORY_BYTES };
}

/** The line the daemon refused as a secret, if that is why it said no. */
export function refusedLine(error: ApiError): number | null {
  if (error.code !== 'invalid_request' || error.params?.reason !== 'secret') return null;
  const line = Number.parseInt(error.params.line ?? '', 10);
  return Number.isFinite(line) && line > 0 ? line : null;
}

/** Where line `line` (1-based) starts and ends in `text`, to select it. */
export function lineRange(text: string, line: number): [number, number] {
  const lines = text.split('\n');
  let start = 0;
  for (let index = 0; index < line - 1 && index < lines.length; index += 1) {
    start += (lines[index]?.length ?? 0) + 1;
  }
  return [start, start + (lines[line - 1]?.length ?? 0)];
}
