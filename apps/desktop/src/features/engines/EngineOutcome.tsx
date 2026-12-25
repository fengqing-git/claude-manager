import { CircleCheck, Clock, UserRoundX } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useProxyFix } from '@/features/errors/useProxyFix';
import { useInstanceById } from '@/ipc/queries';
import type { ClaudeEngine, InstanceId } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import type { EngineSignIn } from './authorizations';
import styles from './EngineOutcome.module.css';
import { failureText, wrongAccountText } from './engineText';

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
  const { t } = useTranslation();
  const view = useInstanceById(instance);
  // Else it was asked for as an authorization (`signInTitle`).
  const { isUnnamed } = signIn;
  const isSignIn = engine === 'cli' && !isUnnamed;
  const state = signIn.authorization?.state;
  const error = signIn.error ?? (state?.kind === 'failed' ? state.error : null);
  const fixOf = useProxyFix();
  const fix = error ? fixOf(error, instance) : undefined;
  const again = (
    <Button
      size="small"
      variant={fix ? 'secondary' : 'primary'}
      isPending={signIn.isStarting}
      onPress={() => signIn.start({ isUnnamed })}
    >
      {t(isSignIn ? 'engine.auth.againCli' : 'engine.auth.again')}
    </Button>
  );
  const cancel = (
    <Button size="small" variant="plain" onPress={onCancel}>
      {t('engine.action.cancel')}
    </Button>
  );
  if (error) {
    return (
      <InlineError
        title={t(isSignIn ? 'engine.auth.failedCli' : 'engine.auth.failed')}
        hint={failureText(t, engine, error, view)}
        details={{ code: error.code, message: error.message }}
        className={styles.failed}
        actions={
          <>
            {cancel}
            {again}
            {fix && (
              <Button size="small" variant="primary" onPress={fix.onAction}>
                {fix.label}
              </Button>
            )}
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
        {wrongAccountText(t, state)}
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
export function EngineDone({
  engine,
  isUnnamed = false,
  email,
}: {
  engine: ClaudeEngine;
  /** As it was asked for (`signInTitle`). */
  isUnnamed?: boolean;
  email?: string;
}) {
  const { t } = useTranslation();
  return (
    <p className={styles.done} role="status">
      <CircleCheck aria-hidden="true" />
      <span className={styles.title}>
        {t(engine === 'cli' && !isUnnamed ? 'engine.auth.doneCli' : 'engine.auth.done')}
      </span>
      {email && <span className={styles.doneEmail}>{email}</span>}
    </p>
  );
}
