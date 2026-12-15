import type { ApiError, ApplyAsDeveloper, DeveloperApplication } from '@/ipc/types';

/** The longest each answer may be, in characters: `MAX_DEVELOPER_*_CHARS` in cm-proto. */
export const APPLICATION_LIMITS = {
  displayName: 40,
  contact: 200,
  portfolio: 500,
  reason: 2000,
} as const;

/** How many applications the store takes from one person a day. */
export const APPLICATIONS_PER_DAY = 5;

export type ApplicationField = keyof typeof APPLICATION_LIMITS;
export type ApplicationDraft = Record<ApplicationField, string>;

export const APPLICATION_FIELDS = [
  'displayName',
  'contact',
  'portfolio',
  'reason',
] as const satisfies readonly ApplicationField[];

export const EMPTY_DRAFT: ApplicationDraft = {
  displayName: '',
  contact: '',
  portfolio: '',
  reason: '',
};

/** Characters as the limits count them: code points, without the spaces around the text. */
export function characters(text: string): number {
  return [...text.trim()].length;
}

export type FieldProblem = 'empty' | 'tooLong';

/** Every answer but the portfolio is needed; none may run past its limit. */
export function fieldProblem(field: ApplicationField, value: string): FieldProblem | null {
  const count = characters(value);
  if (count === 0) return field === 'portfolio' ? null : 'empty';
  return count > APPLICATION_LIMITS[field] ? 'tooLong' : null;
}

export function isComplete(draft: ApplicationDraft): boolean {
  return APPLICATION_FIELDS.every((field) => fieldProblem(field, draft[field]) === null);
}

/** What `developer.apply` sends: each answer trimmed, and no portfolio rather than an empty one. */
export function toApplication(draft: ApplicationDraft): ApplyAsDeveloper {
  const portfolio = draft.portfolio.trim();
  return {
    displayName: draft.displayName.trim(),
    contact: draft.contact.trim(),
    portfolio: portfolio === '' ? null : portfolio,
    reason: draft.reason.trim(),
  };
}

/** Applying again starts from what was sent the last time. */
export function draftFrom(application: DeveloperApplication): ApplicationDraft {
  return {
    displayName: application.displayName,
    contact: application.contact,
    portfolio: application.portfolio ?? '',
    reason: application.reason,
  };
}

/** The answer the store refused, when `invalid_request` names one of the form's. */
export function refusedField(error: ApiError): ApplicationField | null {
  const field = error.code === 'invalid_request' ? error.params?.field : undefined;
  return APPLICATION_FIELDS.find((known) => known === field) ?? null;
}
