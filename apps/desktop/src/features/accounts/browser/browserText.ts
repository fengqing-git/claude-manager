import type { TFunction } from 'i18next';
import type { BrowserStatus } from '@/ipc/types';
import type { StatusTone } from '@/ui/StatusDot';

/** The daemon's `reason` for a browser it closed because it used too much memory. */
const MEMORY_LIMIT = 'browser_memory_limit';

export function browserTone(status: BrowserStatus | null): StatusTone {
  if (status?.state === 'running') return 'ok';
  if (status?.state === 'failed') return 'danger';
  if (status && ['starting', 'stopping', 'blocked'].includes(status.state)) return 'warn';
  return 'off';
}

export function browserHint(status: BrowserStatus, t: TFunction): string {
  if (browserWasClosedForMemory(status)) return t('browser.memoryClosedHint');
  if (status.unavailable) return t(`browser.reasons.${status.unavailable}`);
  return t(status.state === 'failed' ? 'browser.failedHint' : 'browser.blockedHint');
}

export function browserIsBusy(status: BrowserStatus | null): boolean {
  return status?.state === 'starting' || status?.state === 'stopping';
}

export function browserIsUnavailable(status: BrowserStatus | null): status is BrowserStatus {
  return status?.state === 'blocked' || status?.state === 'failed';
}

/** Closed by Claude Manager to protect the computer, not by the person or a failure. */
export function browserWasClosedForMemory(status: BrowserStatus | null): boolean {
  return status?.state === 'stopped' && status.error?.params?.reason === MEMORY_LIMIT;
}

/** Whether the account row explains something about its browser. */
export function browserHasNotice(status: BrowserStatus | null): status is BrowserStatus {
  return browserIsUnavailable(status) || browserWasClosedForMemory(status);
}
