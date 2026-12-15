import type { TFunction } from 'i18next';
import { languageTag, toLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import { formatDateTime } from '@/lib/format';

/** When a mute or suspension ends, as people read it; `null` without an end. */
function endOf(until: string | undefined, language: string): string | null {
  if (!until || Number.isNaN(Date.parse(until))) return null;
  return formatDateTime(until, languageTag(toLanguage(language)));
}

/** What went wrong with a rating, comment or report, said for the person who tried it. */
export function communityErrorText(error: unknown, t: TFunction, language: string): string {
  const apiError = toApiError(error);
  const params = apiError.params ?? {};
  switch (apiError.code) {
    case 'rate_limited': {
      const seconds = Number(params.retryAfter);
      return Number.isFinite(seconds) && seconds > 0
        ? t('storeCommunity.error.rateLimited', { seconds: Math.ceil(seconds) })
        : t('storeCommunity.error.rateLimitedSoon');
    }
    case 'server_unreachable':
      return t('storeCommunity.error.offline');
    case 'plugin_unavailable':
      return t('storeCommunity.error.unavailable');
    case 'store_closed':
      return t('storeCommunity.error.closed');
    case 'muted':
    case 'store_suspended': {
      const which = apiError.code === 'muted' ? 'muted' : 'suspended';
      const until = endOf(params.until, language);
      return until
        ? t(`storeCommunity.error.${which}Until`, { until })
        : t(`storeCommunity.error.${which}`);
    }
    case 'plugin_not_installed':
      return t('storeCommunity.error.notInstalled');
    case 'auth_required':
      return t('storeCommunity.error.signIn');
    case 'not_found':
      return params.what === 'comment'
        ? t('storeCommunity.error.commentGone')
        : describeError(apiError, toLanguage(language)).title;
    case 'invalid_request':
      return params.field === 'text'
        ? t('storeCommunity.error.text')
        : describeError(apiError, toLanguage(language)).title;
    default:
      return describeError(apiError, toLanguage(language)).title;
  }
}

/** Errors that close the whole section rather than one action: nothing can be read or written. */
export function isClosedError(error: unknown): boolean {
  const { code } = toApiError(error);
  return code === 'plugin_unavailable' || code === 'store_closed' || code === 'auth_required';
}
