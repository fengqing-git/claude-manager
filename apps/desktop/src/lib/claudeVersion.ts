// The rules cm-model's `ClaudeVersion` enforces, so forms can explain a problem before the
// daemon refuses it. The daemon stays the authority.

export type ClaudeVersionParts = readonly [major: number, minor: number, patch: number];

export type ClaudeVersionProblem =
  | { kind: 'empty' }
  | { kind: 'format' }
  | { kind: 'too_old'; version: string; minimum: string };

/** The oldest release accepted: the in-app chat needs it. */
export const MINIMUM_CLAUDE_VERSION = '2.1.325';

const MAX_PART_DIGITS = 6;
const PART = new RegExp(`^(0|[1-9][0-9]{0,${MAX_PART_DIGITS - 1}})$`);

/** `2.1.325` as three numbers; null for anything else, `v`, suffixes and padding included. */
export function parseClaudeVersion(text: string): ClaudeVersionParts | null {
  const parts = text.split('.');
  if (parts.length !== 3 || !parts.every((part) => PART.test(part))) return null;
  const [major, minor, patch] = parts.map(Number) as [number, number, number];
  return [major, minor, patch];
}

export function compareClaudeVersions(a: ClaudeVersionParts, b: ClaudeVersionParts): number {
  return a[0] - b[0] || a[1] - b[1] || a[2] - b[2];
}

const MINIMUM = parseClaudeVersion(MINIMUM_CLAUDE_VERSION) as ClaudeVersionParts;

/** What is wrong with a version to pin, after trimming; null when the daemon would take it. */
export function claudeVersionProblem(input: string): ClaudeVersionProblem | null {
  const text = input.trim();
  if (text.length === 0) return { kind: 'empty' };
  const version = parseClaudeVersion(text);
  if (!version) return { kind: 'format' };
  if (compareClaudeVersions(version, MINIMUM) < 0) {
    return { kind: 'too_old', version: text, minimum: MINIMUM_CLAUDE_VERSION };
  }
  return null;
}

/** The newest of these versions that could be pinned, such as what the accounts run. */
export function newestPinnableVersion(versions: readonly (string | undefined)[]): string | null {
  let newest: { text: string; parts: ClaudeVersionParts } | null = null;
  for (const text of versions) {
    if (!text || claudeVersionProblem(text)) continue;
    const parts = parseClaudeVersion(text) as ClaudeVersionParts;
    if (!newest || compareClaudeVersions(parts, newest.parts) > 0) newest = { text, parts };
  }
  return newest?.text ?? null;
}
