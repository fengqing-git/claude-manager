import { useEffect, useId, useRef } from 'react';
import { Button as AriaButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { WebSignIn, WebSignInProblem } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { MethodMark } from './MethodMark';
import type { WebSignInControls } from './useWebSignIn';
import styles from './WebSignIn.module.css';

const PROBLEMS = {
  access_denied: 'accessDenied',
  no_verified_email: 'noVerifiedEmail',
  account_banned: 'accountBanned',
  expired: 'expired',
  server_error: 'serverError',
  invalid_code: 'invalidCode',
  timed_out: 'timedOut',
  server_unreachable: 'serverUnreachable',
  not_saved: 'notSaved',
} as const satisfies Record<WebSignInProblem, string>;

/** The sentence that says why, in words: never the code. */
function useProblemText(signIn: WebSignIn): string {
  const { t } = useTranslation();
  const problem = signIn.problem ?? 'server_error';
  if (problem === 'not_saved' && isWindows()) return t('signIn.web.problem.windows.notSaved');
  return t(`signIn.web.problem.${PROBLEMS[problem]}`, {
    provider: t(`signIn.web.name.${signIn.method}`),
  });
}

export interface WebSignInPanelProps {
  signIn: WebSignIn;
  controls: WebSignInControls;
}

/**
 * In place of the form while a sign-in in the browser waits for it, then why it failed, with
 * trying again first. Its way forward has the focus, and reads out what the panel says.
 */
export function WebSignInPanel({ signIn, controls }: WebSignInPanelProps) {
  const { t } = useTranslation();
  const titleId = useId();
  const textId = useId();
  const action = useRef<HTMLButtonElement>(null);
  const problem = useProblemText(signIn);
  const isWaiting = signIn.state === 'waiting';
  const canRetry = !isWaiting && signIn.problem !== 'account_banned';
  const described = `${titleId} ${textId}`;

  // Esc stops waiting or goes back; the panel is all the window shows.
  const latestCancel = useRef(controls.cancel);
  latestCancel.current = controls.cancel;
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented) return;
      event.preventDefault();
      latestCancel.current();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  // Whenever the way forward changes, it takes the focus: 取消, 再試一次, or 返回.
  const forward = isWaiting ? 'cancel' : canRetry ? 'retry' : 'back';
  useEffect(() => {
    if (forward) action.current?.focus();
  }, [forward]);

  return (
    <div className={styles.panel} data-state={signIn.state}>
      <span className={styles.badge} aria-hidden="true">
        <MethodMark method={signIn.method} size={22} />
        {!isWaiting && (
          <svg className={styles.alert} viewBox="0 0 16 16" aria-hidden="true" focusable="false">
            <path d="M8 4.4v4.4" />
            <circle cx="8" cy="11.6" r="1.1" />
          </svg>
        )}
      </span>
      <div className={styles.text}>
        <p id={titleId} className={styles.title} role={isWaiting ? 'status' : undefined}>
          {isWaiting ? t('signIn.web.waiting') : t(`signIn.web.failed.${signIn.method}`)}
        </p>
        <p id={textId} className={styles.hint}>
          {isWaiting ? t(`signIn.web.waitingHint.${signIn.method}`) : problem}
        </p>
      </div>
      {isWaiting && (
        <AriaButton
          className={styles.reopen}
          isPending={controls.starting !== null}
          onPress={controls.reopen}
        >
          {t('signIn.web.reopen')}
        </AriaButton>
      )}
      {controls.error && <ErrorNotice className={styles.notice} error={controls.error} />}
      <div className={styles.actions}>
        {isWaiting ? (
          <Button
            ref={action}
            size="large"
            className={styles.wide}
            aria-describedby={described}
            isPending={controls.isCancelling}
            onPress={controls.cancel}
          >
            {t('common.cancel')}
          </Button>
        ) : (
          <>
            {canRetry && (
              <Button
                ref={action}
                variant="primary"
                size="large"
                className={styles.wide}
                aria-describedby={described}
                isPending={controls.starting !== null}
                onPress={() => controls.start(signIn.method)}
              >
                {t('signIn.web.retry')}
              </Button>
            )}
            <Button
              ref={canRetry ? undefined : action}
              variant={canRetry ? 'plain' : 'secondary'}
              size="large"
              className={styles.wide}
              aria-describedby={canRetry ? undefined : described}
              isPending={controls.isCancelling}
              onPress={controls.cancel}
            >
              {canRetry ? t('signIn.web.other') : t('signIn.web.back')}
            </Button>
          </>
        )}
      </div>
    </div>
  );
}
