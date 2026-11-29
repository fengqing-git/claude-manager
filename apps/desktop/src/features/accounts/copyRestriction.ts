import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError, type ErrorText } from '@/i18n/errorText';
import type { ApiError, InstanceStatus } from '@/ipc/types';

/**
 * A company seat this person may not copy (see `docs/monitoring.md`): it can't be exported, a
 * copy of it can't be imported, and a copy that came in before the rule can't start here.
 */
const COPY_RESTRICTED: ApiError = {
  code: 'account_copy_restricted',
  message: 'account_copy_restricted',
};

export function isCopyRestrictedError(error: ApiError | null | undefined): boolean {
  return error?.code === COPY_RESTRICTED.code;
}

/** Its Linux is, or was last seen, signed in to such a seat, so it can't be exported. */
export function isExportRestricted(
  status: Pick<InstanceStatus, 'copyRestricted' | 'copyBlocked'>,
): boolean {
  return status.copyRestricted === true || status.copyBlocked === true;
}

/** An imported copy of such a seat: it stays stopped here. */
export function isCopyBlocked(status: Pick<InstanceStatus, 'copyBlocked'>): boolean {
  return status.copyBlocked === true;
}

/**
 * The catalog's words for it, so every place says the same thing; `passage` is both sentences
 * as one, for a single line of text.
 */
export function useCopyRestrictionText(): ErrorText & { passage: string } {
  useTranslation();
  const language = currentLanguage();
  const text = describeError(COPY_RESTRICTED, language);
  const stop = language === 'en' ? '. ' : '。';
  return { ...text, passage: `${text.title}${stop}${text.hint}` };
}
