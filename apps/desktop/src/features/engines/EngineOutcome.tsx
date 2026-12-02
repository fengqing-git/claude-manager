import { CircleCheck, Clock, UserRoundX } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { currentLanguage } from '@/i18n';
import { useInstanceById } from '@/ipc/queries';
import type { ClaudeEngine, InstanceId } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import type { EngineSignIn } from './authorizations';
import styles from './EngineOutcome.module.css';
import { refusedBlock } from './engineRefusal';

/**
 * How a sign-in to an engine ended, when not well: which account agreed instead, that it ran out
 * of time, or what went wrong, each with the way on. Nothing while it runs, or once it is done.
 */
export function EngineOutcome({
  instance,
  engine,
  signIn,
  onOpenDesktop,
  onCancel,
}: {
  instance: InstanceId;
  engine: ClaudeEngine;
  signIn: EngineSignIn;
  /** Opens Claude Desktop, to sign in to another account there. */
  onOpenDesktop?: () => void;
  /** Puts it aside. */
  onCancel: () => void;
}) {
  const { t, i18n } = useTranslation();
  const view = useInstanceById(instance);
  const isCli = engine === 'cli';
  const state = signIn.authorization?.state;
  const error = signIn.error ?? (state?.kind === 'failed' ? state.error : null);
  const again = (
    <Button
      size="small"
      variant="primary"
      isPending={signIn.isStarting}
      onPress={() => signIn.start()}
    >
      {t(isCli ? 'engine.auth.againCli' : 'engine.auth.again')}
    </Button>
  );
  const cancel = (
    <Button size="small" variant="plain" onPress={onCancel}>
      {t('engine.action.cancel')}
    </Button>
  );
  if (error) {
    const block = isCli ? null : refusedBlock(error);
    const text = block
      ? {
          title: t(`engine.need.blocked.${block}.title`),
          hint: t(`engine.need.blocked.${block}.body`),
        }
      : describeAccountError(error, view, currentLanguage());
    const stop = i18n.language === 'en' ? '. ' : '。';
    return (
      <InlineError
        title={t(isCli ? 'engine.auth.failedCli' : 'engine.auth.failed')}
        hint={`${text.title}${stop}${text.hint}`}
        details={{ code: error.code, message: error.message }}
        className={styles.failed}
        actions={
          <>
            {cancel}
            {again}
          </>
        }
      />
    );
  }
  if (state?.kind === 'wrong_account') {
    return (
      <Note
        icon={<UserRoundX />}
        title={t('engine.auth.wrong')}
        actions={
          <>
            {cancel}
            {onOpenDesktop && (
              <Button size="small" onPress={onOpenDesktop}>
                {t('engine.auth.switchDesktop')}
              </Button>
            )}
            {again}
          </>
        }
      >
        {state.got
          ? t('engine.auth.wrongBody', { got: state.got, expected: state.expected })
          : t('engine.auth.wrongBodyUnknown', { expected: state.expected })}
      </Note>
    );
  }
  if (state?.kind === 'expired') {
    return (
      <Note
        icon={<Clock />}
        title={t('engine.auth.expired')}
        actions={
          <>
            {cancel}
            {again}
          </>
        }
      >
        {t('engine.auth.expiredBody')}
      </Note>
    );
  }
  return null;
}

function Note({
  icon,
  title,
  children,
  actions,
}: {
  icon: ReactNode;
  title: string;
  children: ReactNode;
  actions: ReactNode;
}) {
  return (
    <div className={styles.note} role="status">
      <span className={styles.icon} aria-hidden="true">
        {icon}
      </span>
      <div className={styles.words}>
        <p className={styles.title}>{title}</p>
        <p className={styles.body}>{children}</p>
        <div className={styles.actions}>{actions}</div>
      </div>
    </div>
  );
}

/** It went well; whose it is now. */
export function EngineDone({ engine, email }: { engine: ClaudeEngine; email?: string }) {
  const { t } = useTranslation();
  return (
    <p className={styles.done} role="status">
      <CircleCheck aria-hidden="true" />
      <span className={styles.title}>
        {t(engine === 'cli' ? 'engine.auth.doneCli' : 'engine.auth.done')}
      </span>
      {email && <span className={styles.doneEmail}>{email}</span>}
    </p>
  );
}
