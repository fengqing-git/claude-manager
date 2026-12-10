import {
  CircleSlash,
  Clock,
  Fingerprint,
  Hourglass,
  Info,
  ShieldAlert,
  ShieldX,
} from 'lucide-react';
import { type ReactNode, useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { isWindows } from '@/lib/platform';
import { classNames } from '@/ui/classNames';
import { announce } from '@/ui/LiveRegion';
import styles from './PresenceNote.module.css';
import { type PresencePurpose, type PresenceState, unverifiedHint } from './presence';

export interface PresenceNoteProps {
  state: PresenceState;
  /** What asked, so the note names the button or switch that tries again. */
  purpose: PresencePurpose;
  className?: string;
}

type Tone = 'info' | 'neutral' | 'warn';

const AGAIN = {
  addPhone: 'settings.phone.presence.againAddPhone',
  pair: 'settings.phone.presence.againPair',
  fullAccess: 'settings.phone.presence.againFullAccess',
  terminal: 'settings.phone.presence.againTerminal',
  enable: 'settings.phone.presence.againEnable',
  switch: 'settings.phone.presence.againSwitch',
} as const satisfies Record<PresencePurpose, string>;

function waitingHint(purpose: PresencePurpose, windows: boolean) {
  // Adding a phone waits with an empty plate: the note says the code comes next.
  if (purpose === 'addPhone') {
    return windows
      ? 'settings.phone.presence.windows.addPhoneWaitingHint'
      : 'settings.phone.presence.addPhoneWaitingHint';
  }
  return windows
    ? 'settings.phone.presence.windows.waitingHint'
    : 'settings.phone.presence.waitingHint';
}

/**
 * One line about the system's verification: waiting for it, why it let nothing through and how
 * to try again, or that this computer had nothing to verify with. It comes and goes with what
 * it says, so a screen reader hears it through the app's live region.
 */
export function PresenceNote({ state, purpose, className }: PresenceNoteProps) {
  const { t } = useTranslation();
  const windows = isWindows();
  const again = t(AGAIN[purpose]);
  let icon: ReactNode;
  let tone: Tone;
  let title: string;
  let hint: string;
  switch (state.kind) {
    case 'waiting':
      // The button that asked shows the spinner.
      icon = <Fingerprint />;
      tone = 'info';
      title = t('settings.phone.presence.waiting');
      hint = t(waitingHint(purpose, windows));
      break;
    case 'cancelled':
      icon = <CircleSlash />;
      tone = 'neutral';
      title = t('settings.phone.presence.cancelled');
      hint = again;
      break;
    case 'failed':
      icon = <ShieldX />;
      tone = 'warn';
      title = t('settings.phone.presence.failed');
      hint = t(
        windows
          ? 'settings.phone.presence.windows.failedHint'
          : 'settings.phone.presence.failedHint',
      );
      break;
    case 'timedOut':
      icon = <Clock />;
      tone = 'neutral';
      title = t('settings.phone.presence.timedOut');
      hint = again;
      break;
    case 'paused':
      icon = <Hourglass />;
      tone = 'warn';
      title = t('settings.phone.presence.paused');
      hint = t('settings.phone.presence.pausedHint', { seconds: state.seconds });
      break;
    case 'busy':
      icon = <Info />;
      tone = 'neutral';
      title = t('settings.phone.presence.busy');
      hint = t('settings.phone.presence.busyHint');
      break;
    case 'unverified':
      icon = <ShieldAlert />;
      tone = 'warn';
      title = t('settings.phone.presence.unverified');
      hint = t(unverifiedHint(windows));
      break;
  }
  const spoken = `${title} ${hint}`;
  useEffect(() => announce(spoken), [spoken]);
  return (
    <div className={classNames(styles.note, className)} data-tone={tone} data-state={state.kind}>
      <span className={styles.icon} aria-hidden="true">
        {icon}
      </span>
      {/* The space isn't drawn between grid items, but keeps the two apart when read out. */}
      <span className={styles.text}>
        <span className={styles.title}>{title}</span> <span className={styles.hint}>{hint}</span>
      </span>
    </div>
  );
}
