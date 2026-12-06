import {
  CircleCheck,
  CircleX,
  Clock,
  QrCode as QrCodeIcon,
  ScanLine,
  ShieldAlert,
  Smartphone,
  TimerOff,
  Undo2,
  UserX,
} from 'lucide-react';
import { type ReactNode, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { Spinner } from '@/ui/Spinner';
import styles from './AddPhoneSheet.module.css';
import { PhoneGlyph } from './PhoneGlyph';
import { PresenceNote } from './PresenceNote';
import { formatCheck, formatCountdown, platformName, spokenCheck } from './phoneText';
import type { PresenceState } from './presence';
import { QrCode, QrPlaceholder } from './QrCode';
import type { PairingRequest, PairingStage } from './usePairing';

/** Under this, the QR code's countdown turns to the warning color: scan now or make another. */
const URGENT_SECONDS = 15;
/** How long `remote.pairBegin` may take before the sheet says the system is verifying. */
const VERIFYING_NOTE_DELAY = 300;

/** Whether `isOn` has held for `delay`, so an answer that comes at once leaves nothing behind. */
function useHeld(isOn: boolean, delay: number): boolean {
  const [isHeld, setHeld] = useState(false);
  useEffect(() => {
    if (!isOn) {
      setHeld(false);
      return;
    }
    const timer = window.setTimeout(() => setHeld(true), delay);
    return () => window.clearTimeout(timer);
  }, [isOn, delay]);
  return isOn && isHeld;
}

/**
 * The code to scan, with how long it still works; the plate keeps its size in every state.
 * Before the code, the system verifies the person: the note under the empty plate says so, and
 * why no code came when it let nothing through.
 */
export function QrPanel({ stage, secondsLeft }: { stage: PairingStage; secondsLeft: number }) {
  const { t } = useTranslation();
  // A computer with nothing to verify with answers at once; only a dialog keeps it waiting.
  const isVerifying = useHeld(stage.kind === 'starting', VERIFYING_NOTE_DELAY);
  const presence: PresenceState | null =
    stage.kind === 'verifyFailed' ? stage.problem : isVerifying ? { kind: 'waiting' } : null;
  let plate: ReactNode;
  if (stage.kind === 'waiting') {
    plate = (
      <QrCode
        text={stage.qr}
        label={t('settings.phone.pairing.qrLabel')}
        fallback={
          <span className={styles.plateText}>{t('settings.phone.pairing.beginFailed')}</span>
        }
      />
    );
  } else if (stage.kind === 'starting') {
    plate = (
      <QrPlaceholder>
        <Spinner label={t('settings.phone.pairing.generating')} />
      </QrPlaceholder>
    );
  } else if (stage.kind === 'verifyFailed') {
    plate = (
      <QrPlaceholder>
        <QrCodeIcon aria-hidden="true" />
      </QrPlaceholder>
    );
  } else {
    plate = (
      <QrPlaceholder>
        <TimerOff aria-hidden="true" />
        <span className={styles.plateText}>{t('settings.phone.pairing.expired')}</span>
      </QrPlaceholder>
    );
  }
  return (
    <div className={styles.qrPanel}>
      {plate}
      <div className={styles.qrFoot}>
        {presence ? (
          <PresenceNote state={presence} purpose="addPhone" />
        ) : stage.kind === 'starting' ? null : (
          <>
            <p
              className={styles.expiry}
              data-hidden={stage.kind !== 'waiting' || undefined}
              data-urgent={(stage.kind === 'waiting' && secondsLeft <= URGENT_SECONDS) || undefined}
            >
              <Clock aria-hidden="true" />
              {t('settings.phone.pairing.expiresIn', { time: formatCountdown(secondsLeft) })}
            </p>
            {/* A code that ran out is no longer for scanning; the line keeps its place. */}
            <p
              className={styles.scan}
              data-hidden={stage.kind !== 'waiting' || undefined}
              aria-hidden={stage.kind !== 'waiting' || undefined}
            >
              <ScanLine aria-hidden="true" />
              {t('settings.phone.pairing.scan')}
            </p>
            <p
              className={styles.caution}
              data-hidden={stage.kind !== 'waiting' || undefined}
              aria-hidden={stage.kind !== 'waiting' || undefined}
            >
              {t('settings.phone.pairing.caution')}
            </p>
          </>
        )}
      </div>
    </div>
  );
}

/**
 * Who asks, and the code both screens show, with when to allow and when to refuse: a phone that
 * says the code was used, or shows no digits, is not the one asking. Should the daemon still
 * refuse with a presence error once 「允許」 is pressed, why takes the place of those rules.
 */
export function RequestPanel({
  request,
  presence,
}: {
  request: PairingRequest;
  presence: PresenceState | null;
}) {
  const { t } = useTranslation();
  return (
    <div className={styles.request}>
      <PhoneGlyph platform={request.platform} size="large" className={styles.requestGlyph} />
      <h3 className={styles.requestTitle}>
        {t('settings.phone.pairing.requested', { name: request.name })}
      </h3>
      <p className={styles.requestDetail}>
        {platformName(request.platform, t)} ·{' '}
        {t('settings.phone.version', { version: request.appVersion })}
      </p>
      <div className={styles.check}>
        <span className={styles.checkLabel}>{t('settings.phone.pairing.check')}</span>
        <span className={styles.checkDigits} aria-hidden="true">
          {formatCheck(request.check)}
        </span>
        <span className="visually-hidden">{spokenCheck(request.check)}</span>
      </div>
      {presence ? (
        <PresenceNote state={presence} purpose="pair" className={styles.presence} />
      ) : (
        <ul className={styles.checkRules}>
          <li data-rule="allow">
            <CircleCheck aria-hidden="true" />
            {t('settings.phone.pairing.checkHint')}
          </li>
          <li data-rule="decline">
            <CircleX aria-hidden="true" />
            {t('settings.phone.pairing.checkDecline')}
          </li>
        </ul>
      )}
    </div>
  );
}

type Tone = 'ok' | 'warn' | 'neutral';

function Outcome({
  icon,
  tone,
  title,
  children,
}: {
  icon: ReactNode;
  tone: Tone;
  title: string;
  children?: ReactNode;
}) {
  return (
    <div className={styles.outcome}>
      <span className={styles.outcomeIcon} data-tone={tone} aria-hidden="true">
        {icon}
      </span>
      <h3 className={styles.outcomeTitle}>{title}</h3>
      {children}
    </div>
  );
}

/** How a pairing ended, or why it couldn't start, with what to do next in the footer. */
export function OutcomePanel({ stage }: { stage: PairingStage }) {
  const { t } = useTranslation();
  switch (stage.kind) {
    case 'paired':
      return (
        <Outcome
          icon={<CircleCheck />}
          tone="ok"
          title={t('settings.phone.pairing.paired', { name: stage.name })}
        >
          <p className={styles.outcomeBody}>{t('settings.phone.pairing.pairedBody')}</p>
          {stage.isUnverified && (
            <PresenceNote
              state={{ kind: 'unverified' }}
              purpose="pair"
              className={styles.presence}
            />
          )}
        </Outcome>
      );
    case 'timedOut':
      return (
        <Outcome icon={<TimerOff />} tone="neutral" title={t('settings.phone.pairing.timedOut')}>
          <p className={styles.outcomeBody}>{t('settings.phone.pairing.timedOutBody')}</p>
        </Outcome>
      );
    case 'conflict':
      return (
        <Outcome icon={<ShieldAlert />} tone="warn" title={t('settings.phone.pairing.conflict')}>
          <p className={styles.outcomeBody}>{t('settings.phone.pairing.conflictBody')}</p>
        </Outcome>
      );
    case 'declined':
      return (
        <Outcome icon={<UserX />} tone="neutral" title={t('settings.phone.pairing.declined')}>
          <p className={styles.outcomeBody}>{t('settings.phone.pairing.declinedBody')}</p>
        </Outcome>
      );
    case 'withdrawn':
      return (
        <Outcome icon={<Undo2 />} tone="neutral" title={t('settings.phone.pairing.withdrawn')}>
          <p className={styles.outcomeBody}>{t('settings.phone.pairing.withdrawnBody')}</p>
        </Outcome>
      );
    case 'limit':
      return (
        <Outcome
          icon={<Smartphone />}
          tone="neutral"
          title={t('settings.phone.limit', { count: stage.limit })}
        >
          <p className={styles.outcomeBody}>{t('settings.phone.pairing.limitBody')}</p>
        </Outcome>
      );
    case 'allowFailed':
      return (
        <div className={styles.failure}>
          <ErrorNotice
            error={stage.error}
            title={t('settings.phone.pairing.failed', { name: stage.name })}
          />
        </div>
      );
    case 'beginFailed':
      return (
        <div className={styles.failure}>
          <ErrorNotice error={stage.error} title={t('settings.phone.pairing.beginFailed')} />
        </div>
      );
    default:
      return null;
  }
}
