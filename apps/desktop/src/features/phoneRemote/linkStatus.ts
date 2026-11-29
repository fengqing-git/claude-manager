import type { TFunction } from 'i18next';
import type { RemoteLinkReason, RemoteStatus } from '@/ipc/types';
import type { StatusTone } from '@/ui/StatusDot';

/** The button that fixes a paused connection, next to the switch. */
export type LinkFix = 'retryNow' | 'reconnect' | 'retry';

export interface LinkLine {
  /** What the connection is doing, in a few words; null when there is nothing to say. */
  text: string | null;
  tone: StatusTone;
  fix: LinkFix | null;
}

const MINUTE_SECONDS = 60;

/** Why `retrying` waits, when there is a countdown to show. */
type RetryCause = 'unreachable' | 'serverBusy' | 'deviceLimit' | 'rejected' | 'phoneRemoteOff';

function retryCause(reason: RemoteLinkReason | undefined): RetryCause {
  switch (reason) {
    case 'serverBusy':
    case 'deviceLimit':
    case 'rejected':
    case 'phoneRemoteOff':
      return reason;
    default:
      return 'unreachable';
  }
}

/** 「連不上伺服器，10 秒後重試」, in seconds under a minute and minutes after that. */
function retryText(
  cause: RetryCause,
  retryAt: string | undefined,
  now: number,
  t: TFunction,
): string {
  const seconds = retryAt ? Math.ceil((Date.parse(retryAt) - now) / 1000) : 0;
  const when = !(seconds > 0)
    ? t('settings.phone.status.when.now')
    : seconds < MINUTE_SECONDS
      ? t('settings.phone.status.when.seconds', { seconds })
      : t('settings.phone.status.when.minutes', { minutes: Math.ceil(seconds / MINUTE_SECONDS) });
  return t('settings.phone.status.retryLine', {
    cause: t(`settings.phone.status.cause.${cause}`),
    when,
  });
}

/**
 * The line under 「手機遙控」 for every connection state (`docs/daemon-chat/remote.md`
 * 〈設定 › 手機與選單列〉), from the reason the daemon gives. On without a phone, the empty list
 * below says so instead.
 */
export function linkLine(
  status: RemoteStatus,
  now: number,
  t: TFunction,
  isWindows: boolean,
): LinkLine {
  const { link, phones } = status;
  switch (link.state) {
    case 'off':
      return { text: null, tone: 'off', fix: null };
    case 'idle':
      return link.reason === 'signedOut'
        ? { text: t('settings.phone.status.signedOut'), tone: 'warn', fix: null }
        : { text: null, tone: 'off', fix: null };
    case 'connecting':
      return { text: t('settings.phone.status.connecting'), tone: 'warn', fix: null };
    case 'connected': {
      const online = phones.filter((phone) => phone.isOnline).length;
      return {
        text:
          online > 0
            ? t('settings.phone.status.connectedOnline', { count: online })
            : t('settings.phone.status.connected'),
        tone: 'ok',
        fix: null,
      };
    }
    case 'retrying':
      return {
        text: retryText(retryCause(link.reason), link.retryAt, now, t),
        // The server paused it on purpose, for everyone: a pause, not a failure.
        tone: link.reason === 'phoneRemoteOff' ? 'warn' : 'danger',
        fix: 'retryNow',
      };
    case 'replaced':
      return { text: t('settings.phone.status.replaced'), tone: 'warn', fix: 'reconnect' };
    case 'keychainFailed':
      return {
        text: t(
          isWindows
            ? 'settings.phone.status.windows.keychainFailed'
            : 'settings.phone.status.keychainFailed',
        ),
        tone: 'danger',
        fix: 'retry',
      };
  }
}
