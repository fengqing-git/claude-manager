import {
  type ApiError,
  DEVELOPER_KEY_SCOPES,
  type DeveloperKey,
  type DeveloperKeyScope,
  type NewDeveloperKey,
} from '@/ipc/types';
import { characters } from '../apply/applicationDraft';

/** `MAX_DEVELOPER_KEY_NAME_CHARS`, `MAX_DEVELOPER_KEY_DAYS` and `MAX_DEVELOPER_KEYS` in cm-proto. */
export const KEY_LIMITS = { name: 64, days: 180, keys: 10 } as const;

export const DAY_PRESETS = [30, 90, 180] as const;
export const DEFAULT_DAYS = 90;

/** The words for each scope, under a name i18next can hold: it reads `:` as a namespace. */
export const SCOPE_TEXT = {
  'plugins:write': 'pluginsWrite',
  'community:reply': 'communityReply',
  'stats:read': 'statsRead',
} as const satisfies Record<DeveloperKeyScope, string>;

export interface KeyDraft {
  name: string;
  scopes: readonly DeveloperKeyScope[];
  /** Whole days, 1 to `KEY_LIMITS.days`; `NaN` while the custom field is empty. */
  days: number;
}

/** The fields of `developer.createKey`, as `invalid_request` names them. */
export type KeyField = 'name' | 'scopes' | 'expiresInDays';
export type KeyProblem = 'empty' | 'tooLong' | 'none' | 'outOfRange';

export function keyProblems(draft: KeyDraft): Partial<Record<KeyField, KeyProblem>> {
  const problems: Partial<Record<KeyField, KeyProblem>> = {};
  const name = characters(draft.name);
  if (name === 0) problems.name = 'empty';
  else if (name > KEY_LIMITS.name) problems.name = 'tooLong';
  if (draft.scopes.length === 0) problems.scopes = 'none';
  if (!Number.isInteger(draft.days) || draft.days < 1 || draft.days > KEY_LIMITS.days) {
    problems.expiresInDays = 'outOfRange';
  }
  return problems;
}

export function toNewKey(draft: KeyDraft): NewDeveloperKey {
  return {
    name: draft.name.trim(),
    scopes: DEVELOPER_KEY_SCOPES.filter((scope) => draft.scopes.includes(scope)),
    expiresInDays: draft.days,
  };
}

/** The field the store refused, when `invalid_request` names one of the sheet's. */
export function refusedKeyField(error: ApiError): KeyField | null {
  const field = error.code === 'invalid_request' ? error.params?.field : undefined;
  return field === 'name' || field === 'scopes' || field === 'expiresInDays' ? field : null;
}

/** What a key is now: one listed as active may have run out since the list was read. */
export function stateOf(key: DeveloperKey, now: number): DeveloperKey['state'] {
  return key.state === 'active' && Date.parse(key.expiresAt) <= now ? 'expired' : key.state;
}
