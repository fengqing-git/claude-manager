import { CircleCheck } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { AgySignInRequest } from '@/app/dialogs';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useInstanceById } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { SettingsGroup } from '@/ui/SettingsGroup';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import styles from './AgySignInSheet.module.css';
import { AgySignInWays } from './AgySignInWays';
import { agyProblem, agyStage, agyStatusOf, canSignIn, isSignedIn } from './agyModel';
import { agyWho } from './agyText';
import { useAgySignIn } from './useAgySignIn';

/** Long enough to read that it went well. */
const DONE_MS = 1200;

/**
 * Signing an account's Antigravity in, asked for anywhere else than in its settings: its card, or a
 * conversation that could not open. It offers both ways, at the key's field for whoever comes for
 * that, and goes once it is done.
 */
export function AgySignInSheet({ instanceId, ...props }: ModalProps & AgySignInRequest) {
  const view = useInstanceById(instanceId);
  return view ? <SignInSheet {...props} view={view} /> : null;
}

/** What it is signed in with, told apart from the same way anew. */
const standsAt = (view: InstanceView) => {
  const { signIn } = agyStatusOf(view);
  const problem = agyProblem(view);
  return JSON.stringify([signIn, problem && 'at' in problem ? problem.at : null]);
};

function SignInSheet({
  view,
  way,
  onDone,
  isOpen,
  onOpenChange,
}: ModalProps & Omit<AgySignInRequest, 'instanceId'> & { view: InstanceView }) {
  const { t } = useTranslation();
  const signIn = useAgySignIn(view);
  const isBusy = signIn.step !== null || signIn.isSavingKey;
  const stage = agyStage(view);
  const wasBusy = useRef(false);
  if (isBusy) wasBusy.current = true;
  const before = useRef(standsAt(view));
  // A key put in place of another is the same sign-in to look at: only the form can tell.
  const [isStored, setStored] = useState(false);
  const isOther =
    wasBusy.current &&
    isSignedIn(stage) &&
    before.current !== standsAt(view) &&
    agyProblem(view)?.kind !== 'keyRefused';
  const isDone = !isBusy && !signIn.error && (isStored ? stage === 'apiKey' : isOther);
  // Heard once, though closing it brings new handlers.
  const finished = useRef({ onDone, onOpenChange });
  finished.current = { onDone, onOpenChange };
  useEffect(() => {
    if (!isDone) return;
    finished.current.onDone?.();
    const timer = setTimeout(() => finished.current.onOpenChange(false), DONE_MS);
    return () => clearTimeout(timer);
  }, [isDone]);
  const who = agyWho(t, agyStatusOf(view).signIn);
  return (
    <Sheet
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      // A click beside it must not lose what is typed, or the page someone is signing in on.
      isDismissable={false}
      leading={<AccountAvatar instance={view.instance} size="medium" />}
      title={t('agy.account.signIn.title', { name: view.instance.name })}
    >
      <div className={styles.body}>
        {isDone ? (
          <p className={styles.done} role="status">
            <CircleCheck aria-hidden="true" />
            <span className={styles.doneTitle}>
              {t(stage === 'apiKey' ? 'agy.account.key.saved' : 'engine.auth.doneCli')}
            </span>
            {stage === 'account' && who && <span className={styles.doneWho}>{who}</span>}
          </p>
        ) : (
          <>
            {signIn.isStopped && (
              <div role="alert">
                <InlineError
                  tone="warn"
                  title={t('agy.account.signIn.stopped')}
                  actions={
                    <Button size="small" variant="primary" onPress={() => signIn.start(signIn.way)}>
                      {t('agy.account.signIn.startOver')}
                    </Button>
                  }
                />
              </div>
            )}
            <SettingsGroup footer={canSignIn(view) ? undefined : t('agy.account.later')}>
              <AgySignInWays
                view={view}
                signIn={signIn}
                opensAt={way}
                onStored={() => setStored(true)}
              />
            </SettingsGroup>
          </>
        )}
      </div>
    </Sheet>
  );
}
