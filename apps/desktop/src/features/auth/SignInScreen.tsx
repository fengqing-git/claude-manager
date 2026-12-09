import { CloudOff } from 'lucide-react';
import { type RefObject, useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { AppMark } from '@/app/AppMark';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { apiError } from '@/ipc/errors';
import { useAuthStatus, useSignInOptions } from '@/ipc/queries';
import type { AuthStatus, WebSignIn, WebSignInMethod } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { GateWindow } from './GateWindow';
import { SignedOutNotice } from './SignedOutNotice';
import { SignInForm } from './SignInForm';
import styles from './SignInScreen.module.css';
import { useHeightMorph } from './useHeightMorph';
import { type TurnstileRequirement, useTurnstileRequirement } from './useTurnstileRequirement';
import { useWebSignIn } from './useWebSignIn';
import { offeredMethods, WebSignInChoices } from './WebSignInChoices';
import { WebSignInPanel } from './WebSignInPanel';

/**
 * How long the card may wait for the server to say whether it asks for the human check and
 * which ways of signing in in the browser it offers, so it usually appears once, in its final
 * shape. A slower answer opens them in place later.
 */
const HOLD_FOR_OPTIONS = 400;

/** True while `isWaiting`, for at most `HOLD_FOR_OPTIONS` after the screen appeared. */
function useBriefHold(isWaiting: boolean): boolean {
  const [isPatient, setPatient] = useState(true);
  useEffect(() => {
    const timer = window.setTimeout(() => setPatient(false), HOLD_FOR_OPTIONS);
    return () => window.clearTimeout(timer);
  }, []);
  return isWaiting && isPatient;
}

/** The server can't be reached, so there is no human check to show and no code to send. */
function Unreachable() {
  const { t } = useTranslation();
  const { refetch, isFetching } = useAuthStatus();
  const [stillOffline, setStillOffline] = useState(false);
  const text = describeError(
    apiError('server_unreachable', 'the server could not be reached'),
    currentLanguage(),
  );
  const retry = async () => {
    setStillOffline(false);
    const { data } = await refetch();
    // Back online, this screen gives way to the form; otherwise say that nothing changed.
    if (data?.state === 'signedOut' && data.offlineSince) setStillOffline(true);
  };
  return (
    <div className={styles.unreachable}>
      <CloudOff className={styles.unreachableIcon} aria-hidden="true" />
      <p className={styles.unreachableTitle}>{text.title}</p>
      <p className={styles.unreachableHint}>{text.hint}</p>
      <p className={styles.unreachableNote} role="status">
        {stillOffline && !isFetching ? t('signIn.stillUnreachable') : null}
      </p>
      <Button
        variant="primary"
        size="large"
        className={styles.submit}
        isPending={isFetching}
        onPress={() => void retry()}
      >
        {t('common.retry')}
      </Button>
    </div>
  );
}

/**
 * Back from the browser's panel, focus goes to the button that started it, or else the email,
 * so the next try is one key away.
 */
function useFocusAfterPanel(card: RefObject<HTMLElement | null>, signIn?: WebSignIn) {
  const shown = useRef<WebSignInMethod | null>(signIn?.method ?? null);
  useEffect(() => {
    const before = shown.current;
    shown.current = signIn?.method ?? null;
    if (signIn || before === null) return;
    const element = card.current;
    const target =
      element?.querySelector<HTMLElement>(`[data-method="${before}"]`) ??
      element?.querySelector<HTMLElement>('input[type="email"]');
    target?.focus();
  }, [card, signIn]);
}

interface SignInCardProps {
  status: AuthStatus;
  turnstile: TurnstileRequirement;
  methods: readonly WebSignInMethod[];
}

/**
 * The card's body: the email form and the browser's ways under it, or, while one of those is
 * under way or just failed, its panel in their place. The form stays mounted underneath, so
 * what was typed is still there when the person comes back to it.
 */
function SignInCard({ status, turnstile, methods }: SignInCardProps) {
  const { t } = useTranslation();
  const titleId = useId();
  const card = useRef<HTMLElement>(null);
  const isOffline = status.offlineSince !== undefined;
  const signIn = status.webSignIn;
  const controls = useWebSignIn(signIn);
  const view = signIn ? 'browser' : isOffline ? 'offline' : 'form';
  useHeightMorph(card, view);
  useFocusAfterPanel(card, signIn);

  return (
    <section ref={card} className={styles.card} aria-labelledby={titleId}>
      <header className={styles.header}>
        <AppMark className={styles.mark} isEntering />
        <h1 id={titleId} className={styles.title} tabIndex={-1} data-page-title>
          {t('app.name')}
        </h1>
      </header>
      {status.ended && <SignedOutNotice ended={status.ended} />}
      {signIn && <WebSignInPanel signIn={signIn} controls={controls} />}
      {isOffline && !signIn && <Unreachable />}
      {!isOffline && (
        <div className={styles.body} hidden={signIn !== undefined}>
          <SignInForm status={status} turnstile={turnstile} />
          <div className={styles.choices} data-open={methods.length > 0 || undefined}>
            <div className={styles.choicesInner} inert={methods.length === 0}>
              {methods.length > 0 && <WebSignInChoices methods={methods} controls={controls} />}
            </div>
          </div>
        </div>
      )}
    </section>
  );
}

/** Signing in or registering, in the whole window, before anything else of the app. */
export function SignInScreen({ status }: { status: AuthStatus }) {
  // The gate passes the cached status; reading it here too follows every `auth.changed`.
  const current = useAuthStatus().data ?? status;
  const isOffline = current.offlineSince !== undefined;
  const turnstile = useTurnstileRequirement(!isOffline);
  const options = useSignInOptions(!isOffline);
  const isHeld = useBriefHold(!isOffline && turnstile.isRequired === undefined);
  return (
    <GateWindow initialFocus={isOffline ? 'title' : 'none'}>
      {!isHeld && (
        <SignInCard
          status={current}
          turnstile={turnstile}
          methods={isOffline ? [] : offeredMethods(options.data?.methods)}
        />
      )}
    </GateWindow>
  );
}
