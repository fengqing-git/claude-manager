import { ArrowRight, Folder } from 'lucide-react';
import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { GateWindow } from '@/features/auth/GateWindow';
import { StepLayout } from '@/features/onboarding/StepLayout';
import type { Language } from '@/gen/proto/Language';
import { describeError, type ErrorText } from '@/i18n/errorText';
import type { AppLocation, HostBridge, Settle } from '@/ipc/client';
import { tildePath } from '@/lib/paths';
import { Button } from '@/ui/Button';
import appIcon from '../../../src-tauri/icons/source/app-icon.svg';
import { ConfirmMoveDialog } from './ConfirmMoveDialog';
import styles from './LaunchBlockedScreen.module.css';
import { isServiceUnreachable, useSettle } from './useSettle';

const REVEAL_AFTER = 50;

/** The main button, by what the shell does with the app; with `manual` it can do nothing. */
const ACTIONS = {
  move: 'launchBlocked.move',
  reopen: 'launchBlocked.reopen',
  open: 'launchBlocked.open',
  manual: null,
} as const satisfies Record<Settle, string | null>;

function noteKey({ settle, isTranslocated }: AppLocation) {
  if (settle === 'reopen') return 'launchBlocked.reopenNote';
  if (settle === 'open') return 'launchBlocked.openNote';
  return isTranslocated ? 'launchBlocked.translocated' : 'launchBlocked.elsewhere';
}

/** The copy in an Applications folder this one moves to, or opens instead. */
function targetOf({ settle, applications }: AppLocation): string | null {
  return settle === 'move' || settle === 'open' ? applications : null;
}

/**
 * Opened outside the Applications folder, the shell started nothing: no background service, no
 * login item. The whole window asks to move the app, which then opens again from there; how is
 * the shell's decision (`settle`).
 */
export function LaunchBlockedScreen({
  host,
  location,
}: {
  host: HostBridge;
  location: AppLocation;
}) {
  const { t, i18n } = useTranslation();
  const { settle } = location;
  const { step, accounts, problem, start, confirm, cancel } = useSettle(host, settle);
  const isSettling = step === 'settling';
  const isBusy = step === 'checking' || isSettling;
  const isOpening = settle === 'open';

  // A hidden window gets no animation frames: show it once the page has settled.
  useEffect(() => {
    const timer = window.setTimeout(() => host.ready(), REVEAL_AFTER);
    return () => window.clearTimeout(timer);
  }, [host]);
  useEffect(() => host.onQuitRequested(() => void host.quit({ stopAll: false })), [host]);

  const failure: ErrorText | null = !problem
    ? null
    : isServiceUnreachable(problem.error)
      ? { title: t('launchBlocked.unreachableTitle'), hint: t('launchBlocked.unreachableHint') }
      : describeError(problem.error, i18n.language as Language);
  // After a failed move dragging it in Finder is left; a cause that can go away keeps the button.
  const action = !problem || problem.isRetryable ? ACTIONS[settle] : null;
  const target = targetOf(location);

  let progress: string | null = null;
  if (step === 'checking') progress = t('launchBlocked.checking');
  else if (isSettling) progress = t(isOpening ? 'launchBlocked.opening' : 'launchBlocked.moving');

  return (
    <GateWindow>
      <StepLayout
        hero
        icon={
          <div className={styles.journey}>
            <div className={styles.stop}>
              <img className={styles.app} src={appIcon} alt="" draggable={false} />
              <span>Claude Manager</span>
            </div>
            <ArrowRight className={styles.arrow} />
            <div className={`${styles.stop} ${styles.folder}`}>
              <Folder />
              <span>{t('launchBlocked.folder')}</span>
            </div>
          </div>
        }
        title={t(isOpening ? 'launchBlocked.openTitle' : 'launchBlocked.title')}
        subtitle={t('launchBlocked.subtitle')}
        secondary={
          <Button
            variant="plain"
            isDisabled={isSettling}
            onPress={() => void host.quit({ stopAll: false })}
          >
            {t('launchBlocked.quit')}
          </Button>
        }
        primary={
          <>
            <Button
              variant={action ? 'secondary' : 'primary'}
              isDisabled={isSettling}
              onPress={() => void host.revealInFinder(location.path)}
            >
              {t('launchBlocked.reveal')}
            </Button>
            {action && (
              <Button variant="primary" isPending={isBusy} onPress={() => void start()} autoFocus>
                {t(action)}
              </Button>
            )}
          </>
        }
      >
        <dl className={styles.place}>
          <div className={styles.entry}>
            <dt>{t('launchBlocked.where')}</dt>
            <dd className={styles.path}>{tildePath(location.path)}</dd>
          </div>
          {target && (
            <div className={styles.entry}>
              <dt>{t(isOpening ? 'launchBlocked.opens' : 'launchBlocked.destination')}</dt>
              <dd className={styles.path}>{tildePath(target)}</dd>
            </div>
          )}
        </dl>
        <p className={styles.note}>{t(noteKey(location))}</p>
        {progress ? (
          <p className={styles.status} role="status">
            {progress}
          </p>
        ) : failure ? (
          <div className={styles.failure} role="alert">
            <p className={styles.failureTitle}>{failure.title}</p>
            {failure.hint && <p>{failure.hint}</p>}
          </div>
        ) : (
          <p className={styles.manual}>
            {isOpening
              ? t('launchBlocked.openManual')
              : t(action ? 'launchBlocked.manual' : 'launchBlocked.manualOnly')}
          </p>
        )}
        <p className={styles.quiet}>
          {t(isOpening ? 'launchBlocked.openNothingStarted' : 'launchBlocked.nothingStarted')}
        </p>
      </StepLayout>
      <ConfirmMoveDialog
        isOpen={step === 'confirming'}
        accounts={accounts}
        onConfirm={() => void confirm()}
        onCancel={cancel}
      />
    </GateWindow>
  );
}
