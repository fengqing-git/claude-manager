import { ExternalLink } from 'lucide-react';
import { type FormEvent, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { RESTS } from '@/features/codexAccount/useKeptFocus';
import { type StartupStep, StartupSteps, stepStatus } from '@/features/workspace/StartupPanel';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { TextField } from '@/ui/TextField';
import styles from './AgySteps.module.css';
import type { AgySignInFlow } from './useAgySignIn';

/** Where the code that Google's page shows is brought back to. */
function CodeToBring({ onSubmit }: { onSubmit: (code: string) => Promise<void> }) {
  const { t } = useTranslation();
  const [code, setCode] = useState('');
  const [isChecked, setChecked] = useState(false);
  const isSending = useRef(false);
  const field = useRef<HTMLInputElement>(null);
  const typed = code.trim();
  useEffect(() => {
    const rests = field.current?.closest('[data-focus-rests]');
    if (rests && rests === document.activeElement) field.current?.focus({ preventScroll: true });
  }, []);
  return (
    <form
      className={styles.code}
      onSubmit={(event: FormEvent) => {
        event.preventDefault();
        setChecked(true);
        if (!typed) return field.current?.focus();
        if (isSending.current) return;
        isSending.current = true;
        void onSubmit(typed).finally(() => {
          isSending.current = false;
        });
      }}
    >
      <TextField
        aria-label={t('agy.account.signIn.code')}
        inputRef={field}
        className={styles.field}
        isMono
        autoComplete="off"
        spellCheck="false"
        placeholder={t('agy.account.signIn.codePlaceholder')}
        value={code}
        onChange={setCode}
        errorMessage={isChecked && !typed ? t('agy.account.signIn.codeEmpty') : undefined}
      />
      <Button size="small" variant="primary" type="submit">
        {t('agy.account.signIn.submit')}
      </Button>
    </form>
  );
}

/**
 * Signing in with a Google account, step by step: Google's page opens in the account's Chrome
 * inside its sandbox, which is installed first where it is missing, and the person signs in there.
 * Where that page can't find its way back, the code it shows does it.
 */
export function AgySteps({
  view,
  signIn,
  onCancel,
}: {
  view: InstanceView;
  signIn: AgySignInFlow;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const { way, step } = signIn;
  const isCode = way === 'code';
  const isWaiting = step?.kind === 'waiting';
  const isStarting = view.status.state.kind !== 'running';
  const preparing =
    step?.kind === 'starting' && step.isPreparingBrowser
      ? t('engine.auth.preparingBrowser')
      : isStarting
        ? t('phaseDetail.startingLinux')
        : null;
  const current = step?.kind === 'checking' ? 2 : isWaiting ? 1 : 0;
  const doing = isCode ? (
    <CodeToBring onSubmit={signIn.submitCode} />
  ) : (
    <p className={styles.note}>{t('agy.account.signIn.byItself')}</p>
  );
  const parts: Pick<StartupStep, 'label' | 'extra'>[] = [
    {
      label: t('engine.auth.openCli'),
      extra: preparing ? <p className={styles.note}>{preparing}</p> : undefined,
    },
    { label: t(`agy.account.signIn.${isCode ? 'enterCode' : 'finish'}`), extra: doing },
    { label: t('agy.account.signIn.checking') },
  ];
  const steps = parts.map(
    (part, index): StartupStep => ({
      ...part,
      id: String(index),
      status: stepStatus(index, current),
    }),
  );
  return (
    // A second press of Enter on what led here must not call it off.
    <section {...RESTS} className={styles.steps} aria-label={t('agy.account.signIn.steps')}>
      <StartupSteps steps={steps} label={t('agy.account.signIn.steps')} />
      <div className={styles.actions}>
        {isWaiting && (
          <Button size="small" variant="plain" icon={<ExternalLink />} onPress={signIn.openPage}>
            {t('engine.auth.reopen')}
          </Button>
        )}
        {isWaiting && (
          <Button
            size="small"
            variant="plain"
            onPress={() => signIn.start(isCode ? 'browser' : 'code')}
          >
            {t(`agy.account.signIn.${isCode ? 'useAutomatic' : 'useCode'}`)}
          </Button>
        )}
        <Button size="small" variant="plain" onPress={onCancel}>
          {t('common.cancel')}
        </Button>
      </div>
      <p className="visually-hidden" role="status">
        {preparing ?? parts[current]?.label}
      </p>
    </section>
  );
}
