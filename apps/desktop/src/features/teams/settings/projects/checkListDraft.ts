// The one check a folder's list is editing, added or changed: what is typed, the id it would
// take, what is wrong with it, and whether closing the sheet must keep it first.
import { useState } from 'react';
import type { TeamCheckDef } from '@/ipc/types';
import { byteLength } from '../limits';
import {
  BLANK_ISSUES,
  type CheckDraft,
  type CheckIssue,
  checkIssues,
  checkOf,
  DEFAULT_CHECK_ID,
  draftOf,
  MAX_CHECK_ID_CHARS,
  MAX_CHECK_NAME_CHARS,
  MIN_TIMEOUT_MINUTES,
  sameChecks,
  suggestId,
} from './checkListModel';
import { MAX_COMMAND_BYTES, MAX_TIMEOUT_MINUTES } from './checksAdapter';

/** A problem the editor shows, with the words its sentence fills in. */
export interface EditorIssue {
  issue: CheckIssue;
  /** The limit, how long it is now, the repeated id. */
  values: Record<string, string | number>;
}

interface Editing {
  /** The id of the check it changes; null for a new one. */
  originalId: string | null;
  draft: CheckDraft;
  /** The person typed an id: it no longer follows the name. */
  idTouched: boolean;
  /** A save was tried: empty fields say so too. */
  attempted: boolean;
}

/** The words each issue's sentence fills in. */
function valuesOf(issue: CheckIssue, check: TeamCheckDef): Record<string, string | number> {
  switch (issue) {
    case 'idLong':
      return { max: MAX_CHECK_ID_CHARS };
    case 'idRepeated':
      return { id: check.id };
    case 'nameLong':
      return { max: MAX_CHECK_NAME_CHARS };
    case 'commandLong':
      return { max: MAX_COMMAND_BYTES, count: byteLength(check.command) };
    case 'timeoutRange':
      return { least: MIN_TIMEOUT_MINUTES, most: MAX_TIMEOUT_MINUTES };
    default:
      return {};
  }
}

export function useCheckListDraft(list: readonly TeamCheckDef[]) {
  const [editing, setEditing] = useState<Editing | null>(null);
  const isNew = editing?.originalId === null;
  const others = editing
    ? list.filter((check) => check.id !== editing.originalId).map((check) => check.id)
    : [];
  const suggestion = editing ? suggestId(editing.draft.name, others) : '';
  const idValue = editing ? (isNew && !editing.idTouched ? suggestion : editing.draft.id) : '';
  const candidate = editing
    ? checkOf({ ...editing.draft, id: isNew && idValue.trim() === '' ? suggestion : idValue })
    : null;
  const original =
    editing?.originalId != null ? list.find((check) => check.id === editing.originalId) : undefined;
  const issues = candidate ? checkIssues(candidate, others) : [];
  const shownIssues: EditorIssue[] = candidate
    ? issues
        .filter((issue) => editing?.attempted || !BLANK_ISSUES.has(issue))
        .map((issue) => ({ issue, values: valuesOf(issue, candidate) }))
    : [];
  const isChanged =
    editing !== null &&
    candidate !== null &&
    (isNew
      ? editing.draft.name.trim() !== '' ||
        editing.draft.command.trim() !== '' ||
        (editing.idTouched && editing.draft.id.trim() !== '')
      : !original || !sameChecks([candidate], [original]));

  return {
    editing,
    isNew,
    idValue,
    suggestion,
    candidate,
    original,
    shownIssues,
    isChanged,
    isIdFixed: editing?.originalId === DEFAULT_CHECK_ID,
    startAdd: () =>
      setEditing({ originalId: null, draft: draftOf(), idTouched: false, attempted: false }),
    startEdit: (check: TeamCheckDef) =>
      setEditing({
        originalId: check.id,
        draft: draftOf(check),
        idTouched: true,
        attempted: false,
      }),
    change: (change: Partial<CheckDraft>) =>
      setEditing((open) => (open ? { ...open, draft: { ...open.draft, ...change } } : open)),
    changeId: (id: string) =>
      setEditing((open) =>
        open ? { ...open, idTouched: true, draft: { ...open.draft, id } } : open,
      ),
    attempt: () => setEditing((open) => (open ? { ...open, attempted: true } : open)),
    close: () => setEditing(null),
  };
}
