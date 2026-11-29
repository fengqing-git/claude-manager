import { useEffect, useRef, useState } from 'react';
import { toApiError } from '@/ipc/errors';
import { useAuthMutation, useDaemonMutation } from '@/ipc/mutations';
import type { ApiError } from '@/ipc/types';
import { CODE_LENGTH, type CodeFieldHandle } from './CodeField';
import { type ErrorField, errorField, isEmail, retryAfter, sameEmail } from './signInErrors';
import type { TurnstileAction } from './turnstile';
import { useCountdown } from './useCountdown';
import type { TurnstileRequirement } from './useTurnstileRequirement';

export type AuthMode = TurnstileAction;

/** The server sends one code a minute to an address (design.md §7). */
const RESEND_AFTER = 60_000;

/** Problems found before asking the server. */
export interface LocalErrors {
  email?: 'invalid';
  turnstile?: 'missing';
  code?: 'incomplete';
}

export interface PlacedError {
  field: ErrorField;
  error: ApiError;
}

/**
 * Everything the sign-in and registration form knows: the fields, the human check's token (when
 * the server asks for one), the code that was sent, and which problem belongs to which field.
 */
export function useSignInForm(turnstile: TurnstileRequirement) {
  const [mode, setModeState] = useState<AuthMode>('login');
  const [email, setEmailState] = useState('');
  const [code, setCodeState] = useState('');
  const [token, setTokenState] = useState<string | null>(null);
  const [turnstileReset, setTurnstileReset] = useState(0);
  const [sent, setSent] = useState<{ email: string; until: number } | null>(null);
  const [blockedUntil, setBlockedUntil] = useState<number | null>(null);
  const [local, setLocal] = useState<LocalErrors>({});
  const [server, setServer] = useState<PlacedError | null>(null);
  /** A send that waits to learn whether the server asks for the check. */
  const [isAwaitingCheck, setAwaitingCheck] = useState(false);
  const [wantsCheckFocus, setWantsCheckFocus] = useState(false);
  const lastAction = useRef<'send' | 'submit'>('send');
  const isCheckRequired = turnstile.isRequired;

  const emailRef = useRef<HTMLInputElement>(null);
  const codeRef = useRef<CodeFieldHandle>(null);

  const sendCode = useDaemonMutation('auth.sendCode');
  const login = useAuthMutation('auth.login');
  const register = useAuthMutation('auth.register');
  const isSubmitting = login.isPending || register.isPending;

  const cooldown = useCountdown(sent && sameEmail(sent.email, email) ? sent.until : null);
  const blocked = useCountdown(blockedUntil);

  // A rate limit that ran out takes its message with it.
  useEffect(() => {
    if (blocked > 0 || blockedUntil === null) return;
    setBlockedUntil(null);
    setServer((current) => (current?.error.code === 'rate_limited' ? null : current));
  }, [blocked, blockedUntil]);

  const focusField = (field: ErrorField | keyof LocalErrors, select = false) => {
    requestAnimationFrame(() => {
      if (field === 'email') emailRef.current?.focus();
      else if (field === 'code') codeRef.current?.focus({ select });
    });
  };

  const resetTurnstile = () => {
    setTokenState(null);
    setTurnstileReset((count) => count + 1);
  };

  const place = (failure: unknown) => {
    const error = toApiError(failure);
    const placed = errorField(error);
    // Without the check on screen, nothing would show its problem.
    const field = placed === 'turnstile' && isCheckRequired !== true ? 'form' : placed;
    if (error.code === 'rate_limited') setBlockedUntil(Date.now() + retryAfter(error) * 1000);
    setServer({ field, error });
    focusField(field, true);
  };

  const clearServer = (field: ErrorField) =>
    setServer((current) =>
      current?.field === field && current.error.code !== 'rate_limited' ? null : current,
    );

  const attemptSend = (isResumed: boolean) => {
    lastAction.current = 'send';
    if (sendCode.isPending || (isAwaitingCheck && !isResumed) || cooldown > 0 || blocked > 0) {
      return;
    }
    const address = email.trim();
    const problems: LocalErrors = {};
    if (!isEmail(address)) problems.email = 'invalid';
    if (isCheckRequired === true && !token) problems.turnstile = 'missing';
    setLocal(problems);
    setServer(null);
    if (problems.email) focusField('email');
    if (problems.email || problems.turnstile) return;
    if (isCheckRequired === undefined) {
      setAwaitingCheck(true);
      return;
    }
    const turnstileToken = isCheckRequired ? (token ?? '') : '';
    if (isCheckRequired) resetTurnstile();
    sendCode.mutate(
      { email: address, purpose: mode, turnstileToken },
      {
        onSuccess() {
          setSent({ email: address, until: Date.now() + RESEND_AFTER });
          setCodeState('');
          focusField('code');
        },
        onError(failure) {
          // Switched back on since the screen asked: show the check, which is all that's missing.
          if (!turnstileToken && toApiError(failure).code === 'turnstile_failed') {
            turnstile.insist();
            setWantsCheckFocus(true);
            return;
          }
          place(failure);
        },
      },
    );
  };
  const send = () => attemptSend(false);

  // A send made before the answer goes on once it comes: at once, or after the check.
  const latestAttemptSend = useRef(attemptSend);
  latestAttemptSend.current = attemptSend;
  useEffect(() => {
    if (!isAwaitingCheck || isCheckRequired === undefined) return;
    setAwaitingCheck(false);
    if (isCheckRequired) setWantsCheckFocus(true);
    else latestAttemptSend.current(true);
  }, [isAwaitingCheck, isCheckRequired]);

  const submit = (typedCode = code) => {
    lastAction.current = 'submit';
    if (isSubmitting || blocked > 0) return;
    const address = email.trim();
    const problems: LocalErrors = {};
    if (!isEmail(address)) problems.email = 'invalid';
    if (typedCode.length !== CODE_LENGTH) problems.code = 'incomplete';
    setLocal(problems);
    setServer(null);
    const first = (['email', 'code'] as const).find((field) => problems[field]);
    if (first) {
      focusField(first);
      return;
    }
    const request = { email: address, code: typedCode };
    if (mode === 'login') login.mutate(request, { onError: place });
    else register.mutate(request, { onError: place });
  };

  return {
    mode,
    email,
    code,
    token,
    turnstileReset,
    /** Whether the server asks for the human check; undefined until it said. */
    isCheckRequired,
    /** The check should take focus once it can: the server asked for it after a send. */
    wantsCheckFocus,
    checkFocusTaken() {
      setWantsCheckFocus(false);
    },
    /** The address the last code went to, while it is still the one typed. */
    sentTo: sent && sameEmail(sent.email, email) ? sent.email : null,
    /** Seconds before another code can be sent: after a send, or a rate limit. */
    cooldown: Math.max(cooldown, blocked),
    /** Seconds the server asked to wait before trying again. */
    blocked,
    local,
    server,
    isSending: sendCode.isPending || isAwaitingCheck,
    isSubmitting,
    refs: { email: emailRef, code: codeRef },
    setMode(next: AuthMode) {
      if (next === mode) return;
      setModeState(next);
      setAwaitingCheck(false);
      resetTurnstile();
      setSent(null);
      setCodeState('');
      setLocal({});
      setServer((current) => (current?.error.code === 'rate_limited' ? current : null));
    },
    setEmail(next: string) {
      setEmailState(next);
      setLocal(({ email: _email, ...rest }) => rest);
      clearServer('email');
    },
    setCode(next: string) {
      setCodeState(next);
      setLocal(({ code: _code, ...rest }) => rest);
      clearServer('code');
    },
    setToken(next: string | null) {
      setTokenState(next);
      if (next) {
        setLocal(({ turnstile: _turnstile, ...rest }) => rest);
        clearServer('turnstile');
      }
    },
    send,
    submit,
    /** Repeats what failed last, for the form-level error's 「重試」. */
    retry() {
      if (lastAction.current === 'send') send();
      else submit();
    },
  };
}

export type SignInForm = ReturnType<typeof useSignInForm>;
