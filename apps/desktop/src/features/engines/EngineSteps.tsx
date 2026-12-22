import { ExternalLink } from 'lucide-react';
import { type FormEvent, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { type StartupStep, StartupSteps, stepStatus } from '@/features/workspace/StartupPanel';
import type { ClaudeEngine, EngineAuthorizationState } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { TextField } from '@/ui/TextField';
import type { EngineSignIn } from './authorizations';
import styles from './EngineSteps.module.css';

/** The step an authorization under way is on. */
export function authorizationStep(state: EngineAuthorizationState['kind'] | null): number {
  switch (state) {
    case 'waiting':
      return 1;
    case 'checking':
      return 2;
    case 'done':
      return 3;
    default:
      return 0;
  }
}

/** The step's own unfolding, which the field scrolls into view after. */
export const UNFOLD_MS = 320;

/** The code the page shows, on its way back to Claude Code. */
function CodeForm({ signIn, isRefused }: { signIn: EngineSignIn; isRefused: boolean }) {
  const { t } = useTranslation();
  const [code, setCode] = useState('');
  const [isEmpty, setEmpty] = useState(false);
  const [isSending, setSending] = useState(false);
  const form = useRef<HTMLFormElement>(null);
  const input = useRef<HTMLInputElement>(null);
  // Ready for the code the person comes back with, unless they are typing somewhere else.
  useEffect(() => {
    const active = document.activeElement;
    if (!active || active === document.body || active.contains(form.current)) {
      input.current?.focus({ preventScroll: true });
    }
    const timer = setTimeout(
      () =>
        form.current
          ?.closest('[data-engine-steps]')
          ?.scrollIntoView?.({ block: 'nearest', behavior: 'smooth' }),
      UNFOLD_MS,
    );
    return () => clearTimeout(timer);
  }, []);
  // The one the page refused goes; the field waits for the next.
  useEffect(() => {
    if (!isRefused) return;
    setCode('');
    input.current?.focus();
  }, [isRefused]);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    const text = code.trim();
    if (text === '') {
      setEmpty(true);
      input.current?.focus();
      return;
    }
    setSending(true);
    void signIn.submitCode(text).finally(() => setSending(false));
  };
  return (
    <form ref={form} className={styles.code} onSubmit={submit}>
      <TextField
        aria-label={t('engine.auth.code')}
        placeholder={t('engine.auth.codePlaceholder')}
        isMono
        size="large"
        value={code}
        onChange={(value) => {
          setCode(value);
          setEmpty(false);
        }}
        autoComplete="off"
        spellCheck="false"
        maxLength={512}
        inputRef={input}
        errorMessage={
          isEmpty
            ? t('engine.auth.codeEmpty')
            : isRefused && code === ''
              ? t('engine.auth.codeRefused')
              : undefined
        }
        className={styles.field}
      />
      <Button type="submit" variant="primary" size="large" isPending={isSending}>
        {t('engine.auth.submit')}
      </Button>
    </form>
  );
}

/**
 * Signing in to an engine, step by step: the page opens in the account's Chrome inside Linux,
 * which is installed first where it is missing; the person agrees there, and Claude Code
 * finishes. Only a page that does not return to Claude Code by itself has a code to bring back.
 */
export function EngineSteps({
  engine,
  signIn,
  onCancel,
}: {
  engine: ClaudeEngine;
  signIn: EngineSignIn;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const state = signIn.authorization?.state ?? null;
  // While Claude Code waits, the daemon says whether this page signs in by itself.
  const isAutomatic = state?.kind === 'waiting' ? state.isAutomatic === true : true;
  const current = authorizationStep(state?.kind ?? null);
  const isSignIn = engine === 'cli' && !signIn.isUnnamed;
  const isRefused = state?.kind === 'waiting' && state.isCodeRefused === true;
  const isPreparingBrowser = state?.kind === 'starting' && state.isPreparingBrowser === true;
  const agreeing = isAutomatic ? (
    <div className={styles.agree}>
      <p className={styles.note}>{t('engine.auth.guestNote')}</p>
      {/* A Chrome window closed meanwhile need not cost the sign-in: the page opens again. */}
      {state?.kind === 'waiting' && (
        <p className={styles.note}>
          {t('engine.auth.guestLost', { reopen: t('engine.auth.reopen') })}
        </p>
      )}
    </div>
  ) : (
    <div className={styles.agree}>
      <CodeForm signIn={signIn} isRefused={isRefused} />
    </div>
  );
  const steps: StartupStep[] = [
    {
      id: 'open',
      label: t(isSignIn ? 'engine.auth.openCli' : 'engine.auth.open'),
      extra: isPreparingBrowser ? (
        <div className={styles.agree}>
          <p className={styles.note} role="status">
            {t('engine.auth.preparingBrowser')}
          </p>
        </div>
      ) : undefined,
    },
    {
      id: 'agree',
      label: t(isSignIn ? 'engine.auth.agreeCli' : 'engine.auth.agree'),
      extra: agreeing,
    },
    { id: 'finish', label: t(isSignIn ? 'engine.auth.finishCli' : 'engine.auth.finish') },
  ].map((step, index) => ({ ...step, status: stepStatus(index, current) }));
  return (
    <div className={styles.steps} data-engine-steps="">
      <StartupSteps steps={steps} label={t('engine.auth.steps')} />
      <div className={styles.actions}>
        {state?.kind === 'waiting' && (
          <Button
            size="small"
            variant="plain"
            icon={<ExternalLink />}
            onPress={() => signIn.openPage()}
          >
            {t('engine.auth.reopen')}
          </Button>
        )}
        <Button size="small" variant="plain" className={styles.cancel} onPress={onCancel}>
          {t('engine.action.cancel')}
        </Button>
      </div>
    </div>
  );
}
