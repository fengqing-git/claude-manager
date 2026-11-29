// A project's check list (驗收清單, docs/team-dispatch.md〈任務驗收從允許清單挑〉) as the team file
// edits it: the daemon's rules, checked here first so a row says what is wrong before it is sent,
// its refusals turned back into the row they name, moving a row, and an id from a name.
import type {
  ApiError,
  TeamCheckDef,
  TeamCheckWhen,
  TeamIntegration,
  TeamsProject,
  WorkPlatform,
} from '@/ipc/types';
import { byteLength, charLength } from '../limits';
import { DEFAULT_TIMEOUT_MINUTES, MAX_COMMAND_BYTES, MAX_TIMEOUT_MINUTES } from './checksAdapter';

// The daemon's limits (cm-proto `teams_checks`).
export const MAX_PROJECT_CHECKS = 16;
export const MAX_CHECK_ID_CHARS = 32;
export const MAX_CHECK_NAME_CHARS = 80;
export const MIN_TIMEOUT_MINUTES = 1;
/** The check the project's old single command became; older apps still edit it. */
export const DEFAULT_CHECK_ID = 'default';

export const WHEN_ORDER: readonly TeamCheckWhen[] = ['task', 'merge', 'final'];

/** Where a check runs: `work` is the platform left out, where the task runs. */
export type CheckPlace = WorkPlatform | 'work';
export const PLACES: readonly CheckPlace[] = ['work', 'linux', 'mac', 'windows'];

export function placeOf(check: Pick<TeamCheckDef, 'platform'>): CheckPlace {
  return check.platform ?? 'work';
}

export function platformOf(place: CheckPlace): WorkPlatform | undefined {
  return place === 'work' ? undefined : place;
}

/**
 * Which editor the team file shows: the list when the daemon knows lists (it answers
 * `teams.integrations`, or a project already has one), the single command for an older daemon,
 * and nothing yet while that is still unknown.
 */
export type CheckEditorKind = 'list' | 'single' | 'unknown';

export function checkEditorKind(
  integrations: readonly TeamIntegration[] | null | undefined,
  integrationsFailed: boolean,
  projects: readonly TeamsProject[] | undefined,
): CheckEditorKind {
  if (projects?.some((project) => (project.checks?.length ?? 0) > 0)) return 'list';
  if (Array.isArray(integrations)) return 'list';
  if (integrations === null || integrationsFailed) return 'single';
  return 'unknown';
}

export function isCheckId(id: string): boolean {
  return /^[a-z0-9_-]{1,32}$/.test(id);
}

/** A check as the editor holds it while typing: every field a plain value. */
export interface CheckDraft {
  id: string;
  name: string;
  command: string;
  timeoutMinutes: number;
  place: CheckPlace;
  when: TeamCheckWhen[];
}

export function draftOf(check?: TeamCheckDef): CheckDraft {
  return {
    id: check?.id ?? '',
    name: check?.name ?? '',
    command: check?.command ?? '',
    timeoutMinutes: check?.timeoutMinutes ?? DEFAULT_TIMEOUT_MINUTES,
    place: check ? placeOf(check) : 'work',
    when: check ? [...check.when] : ['task'],
  };
}

/** `when` in the order the editor lists it, whatever order it was chosen in. */
export function sortedWhen(when: readonly TeamCheckWhen[]): TeamCheckWhen[] {
  return [...when].sort((first, second) => WHEN_ORDER.indexOf(first) - WHEN_ORDER.indexOf(second));
}

/** What a draft sends: words trimmed, an empty name left out, the platform only when chosen. */
export function checkOf(draft: CheckDraft): TeamCheckDef {
  const name = draft.name.trim();
  const platform = platformOf(draft.place);
  return {
    id: draft.id.trim(),
    ...(name === '' ? {} : { name }),
    command: draft.command.trim(),
    timeoutMinutes: draft.timeoutMinutes,
    ...(platform ? { platform } : {}),
    when: sortedWhen(draft.when),
  };
}

export type CheckField = 'id' | 'name' | 'command' | 'timeout' | 'when';

export type CheckIssue =
  | 'idEmpty'
  | 'idChars'
  | 'idLong'
  | 'idRepeated'
  | 'nameLong'
  | 'nameLines'
  | 'commandEmpty'
  | 'commandLong'
  | 'commandNul'
  | 'timeoutRange'
  | 'whenNone'
  | 'whenRepeated';

export const ISSUE_FIELD: Readonly<Record<CheckIssue, CheckField>> = {
  idEmpty: 'id',
  idChars: 'id',
  idLong: 'id',
  idRepeated: 'id',
  nameLong: 'name',
  nameLines: 'name',
  commandEmpty: 'command',
  commandLong: 'command',
  commandNul: 'command',
  timeoutRange: 'timeout',
  whenNone: 'when',
  whenRepeated: 'when',
};

/** Issues that only mean nothing was typed yet: shown once a save was tried. */
export const BLANK_ISSUES: ReadonlySet<CheckIssue> = new Set(['idEmpty', 'commandEmpty']);

/** What the daemon would refuse in `check`, given the ids the project's other checks have. */
export function checkIssues(check: TeamCheckDef, otherIds: readonly string[]): CheckIssue[] {
  const issues: CheckIssue[] = [];
  if (check.id === '') issues.push('idEmpty');
  else {
    if (!/^[a-z0-9_-]*$/.test(check.id)) issues.push('idChars');
    if (charLength(check.id) > MAX_CHECK_ID_CHARS) issues.push('idLong');
    if (otherIds.includes(check.id)) issues.push('idRepeated');
  }
  if (check.name !== undefined) {
    if (/[\r\n]/.test(check.name)) issues.push('nameLines');
    if (charLength(check.name) > MAX_CHECK_NAME_CHARS) issues.push('nameLong');
  }
  if (check.command.trim() === '') issues.push('commandEmpty');
  else {
    if (check.command.includes('\0')) issues.push('commandNul');
    if (byteLength(check.command) > MAX_COMMAND_BYTES) issues.push('commandLong');
  }
  if (
    !Number.isInteger(check.timeoutMinutes) ||
    check.timeoutMinutes < MIN_TIMEOUT_MINUTES ||
    check.timeoutMinutes > MAX_TIMEOUT_MINUTES
  ) {
    issues.push('timeoutRange');
  }
  if (check.when.length === 0) issues.push('whenNone');
  else if (new Set(check.when).size !== check.when.length) issues.push('whenRepeated');
  return issues;
}

/** Each row's issues, a repeated id on the later row, and whether the list holds too many. */
export function listIssues(list: readonly TeamCheckDef[]): {
  isFull: boolean;
  rows: CheckIssue[][];
} {
  return {
    isFull: list.length > MAX_PROJECT_CHECKS,
    rows: list.map((check, index) =>
      checkIssues(
        check,
        list.slice(0, index).map((other) => other.id),
      ),
    ),
  };
}

/** The reasons the daemon gives for a refused row (`field: checks`). */
export const REFUSAL_REASONS = [
  'bad_id',
  'repeated',
  'too_long',
  'bad_name',
  'out_of_range',
  'no_when',
] as const;
export type RefusalReason = (typeof REFUSAL_REASONS)[number];

/**
 * A refused list: one row (by its place in the list sent), too many checks, or the list as a
 * whole (`both`, or a refusal naming no row).
 */
export type ListRefusal =
  | { kind: 'row'; index: number; reason: RefusalReason | 'unknown' }
  | { kind: 'full' }
  | { kind: 'list' };

/** What a `teams.setProject {checks}` refusal says; null when it is not about the list. */
export function refusalOf(error: ApiError): ListRefusal | null {
  if (error.code !== 'invalid_request') return null;
  const params = error.params ?? {};
  if (params.reason === 'both') return { kind: 'list' };
  if (params.field !== 'checks') return null;
  const index = params.index === undefined ? Number.NaN : Number(params.index);
  if (!Number.isInteger(index) || index < 0) {
    return params.reason === 'too_long' ? { kind: 'full' } : { kind: 'list' };
  }
  const known = (REFUSAL_REASONS as readonly string[]).includes(params.reason ?? '');
  return { kind: 'row', index, reason: known ? (params.reason as RefusalReason) : 'unknown' };
}

/** The list with the item at `from` taken out and put at `to`. */
export function moved<T>(list: readonly T[], from: number, to: number): T[] {
  if (from === to || from < 0 || from >= list.length) return [...list];
  const next = [...list];
  const [item] = next.splice(from, 1);
  next.splice(Math.max(0, Math.min(to, next.length)), 0, item as T);
  return next;
}

/** Where a lifted row goes for a key, or null when the key does not move it. */
export function keyTarget(key: string, at: number, total: number): number | null {
  const last = total - 1;
  switch (key) {
    case 'ArrowUp':
      return Math.max(0, at - 1);
    case 'ArrowDown':
      return Math.min(last, at + 1);
    case 'Home':
      return 0;
    case 'End':
      return last;
    default:
      return null;
  }
}

/** The index a row dragged from `from` takes with the pointer at `y`, by the rows' middles. */
export function landingAt(
  rects: readonly Pick<DOMRect, 'top' | 'bottom'>[],
  from: number,
  y: number,
): number {
  let to = 0;
  rects.forEach((rect, index) => {
    if (index !== from && y > (rect.top + rect.bottom) / 2) to += 1;
  });
  return to;
}

/**
 * An id from a check's name: lowercase letters, digits, `-` and `_`, the rest made `-`; `check`
 * when nothing is left (a name in Chinese), and a number after it when the project has it.
 */
export function suggestId(name: string, taken: readonly string[]): string {
  const trimEnds = (text: string) => text.replace(/^[-_]+|[-_]+$/g, '');
  const base =
    trimEnds(
      trimEnds(
        name
          .normalize('NFKD')
          .replace(/[̀-ͯ]/g, '')
          .toLowerCase()
          .replace(/[^a-z0-9_-]+/g, '-')
          .replace(/-{2,}/g, '-'),
      ).slice(0, MAX_CHECK_ID_CHARS),
    ) || 'check';
  if (!taken.includes(base)) return base;
  for (let count = 2; ; count += 1) {
    const suffix = `-${count}`;
    const id = `${trimEnds(base.slice(0, MAX_CHECK_ID_CHARS - suffix.length))}${suffix}`;
    if (!taken.includes(id)) return id;
  }
}

/** One check as a comparable line, whatever order its fields came in. */
function signatureOf(check: TeamCheckDef): string {
  return [
    check.id,
    check.name ?? '',
    check.command,
    check.timeoutMinutes,
    check.platform ?? '',
    sortedWhen(check.when).join(','),
  ].join('\u0000');
}

export function sameChecks(
  first: readonly TeamCheckDef[],
  second: readonly TeamCheckDef[],
): boolean {
  return (
    first.length === second.length &&
    first.every((check, index) => signatureOf(check) === signatureOf(second[index] as TeamCheckDef))
  );
}

/** A check with when, where or how long changed, as a row's picks change them. */
export function withSettings(
  check: TeamCheckDef,
  change: Partial<{ when: TeamCheckWhen[]; place: CheckPlace; timeoutMinutes: number }>,
): TeamCheckDef {
  const next: TeamCheckDef = {
    ...check,
    when: change.when ? sortedWhen(change.when) : check.when,
    timeoutMinutes: change.timeoutMinutes ?? check.timeoutMinutes,
  };
  if (change.place !== undefined) {
    const platform = platformOf(change.place);
    if (platform) next.platform = platform;
    else delete next.platform;
  }
  return next;
}

/** The list with a draft kept: in place of the check it edits, else added at the end. */
export function withCheck(
  list: readonly TeamCheckDef[],
  originalId: string | null,
  check: TeamCheckDef,
): { list: TeamCheckDef[]; index: number } {
  const at = originalId === null ? -1 : list.findIndex((one) => one.id === originalId);
  if (at < 0) return { list: [...list, check], index: list.length };
  return { list: list.map((one, index) => (index === at ? check : one)), index: at };
}

/**
 * The list an undo puts back: as it was when nothing changed since the removal, else the removed
 * check back near its place among the checks as they are now. Null when it cannot go back (its
 * id is taken again, or the list is full).
 */
export function withCheckBack(
  now: readonly TeamCheckDef[],
  afterRemoval: readonly TeamCheckDef[],
  before: readonly TeamCheckDef[],
  check: TeamCheckDef,
  at: number,
): TeamCheckDef[] | null {
  if (sameChecks(now, afterRemoval)) return [...before];
  if (now.some((one) => one.id === check.id) || now.length >= MAX_PROJECT_CHECKS) return null;
  return now.toSpliced(Math.min(at, now.length), 0, check);
}
