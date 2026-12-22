import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import type { EngineSignInRequest } from '@/app/dialogs';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useAccountDesktop } from '@/features/accounts/desktop/useAccountDesktop';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { useInstanceById } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import { useEngineSignIn } from './authorizations';
import { EngineDone, EngineOutcome } from './EngineOutcome';
import styles from './EngineSignInSheet.module.css';
import { EngineSteps } from './EngineSteps';
import { enginesOf } from './engineModel';
import { signInTitle } from './engineText';
import { useSignInPlace } from './offers/inPlace';

/** Long enough to read that it went well. */
const DONE_MS = 1200;

/**
 * Signing Claude Code in to one of an account's engines, asked for anywhere else than in the
 * conversation itself: a member card, a goal that waits, the engine menu, the word about a
 * sign-in to Claude Desktop. It starts at once.
 */
export function EngineSignInSheet({ instanceId, ...props }: ModalProps & EngineSignInRequest) {
  const view = useInstanceById(instanceId);
  if (!view) return null;
  return <SignInSheet {...props} view={view} />;
}

function SignInSheet({
  view,
  engine,
  isUnnamed: asksUnnamed = false,
  onDone,
  isOpen,
  onOpenChange,
}: ModalProps & Omit<EngineSignInRequest, 'instanceId'> & { view: InstanceView }) {
  const { t } = useTranslation();
  const { id, name } = view.instance;
  const signIn = useEngineSignIn(id, engine);
  const desktop = useAccountDesktop(id);
  const sides = useBothSides(view);
  const state = signIn.authorization?.state;
  const isDone = state?.kind === 'done';
  // One that runs already may have been asked for elsewhere.
  const isUnnamed = asksUnnamed || signIn.isUnnamed;
  const email = signIn.authorization?.email ?? enginesOf(view.status)[engine].email;
  const whose = email && <span className={styles.email}>{email}</span>;
  const hasFailed =
    !isDone && !signIn.isRunning && Boolean(signIn.error || (state && state.kind !== 'cancelled'));

  // Closed before the daemon answered, it may have started all the same.
  useSignInPlace(id, isOpen || signIn.isStarting);

  // Asked for by opening it; one under way goes on.
  const isAsked = useRef(false);
  const { start, isRunning } = signIn;
  useEffect(() => {
    if (isAsked.current || !isOpen) return;
    isAsked.current = true;
    if (!isRunning) start({ isUnnamed: asksUnnamed });
  }, [isOpen, isRunning, start, asksUnnamed]);

  // Heard once, though closing it brings new handlers.
  const finished = useRef({ onDone, onOpenChange });
  finished.current = { onDone, onOpenChange };
  useEffect(() => {
    if (!isDone) return;
    finished.current.onDone?.();
    const timer = setTimeout(() => finished.current.onOpenChange(false), DONE_MS);
    return () => clearTimeout(timer);
  }, [isDone]);

  return (
    <Sheet
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      size="small"
      // A click beside it must not lose the page someone is signing in on.
      isDismissable={false}
      leading={<AccountAvatar instance={view.instance} size="medium" />}
      title={signInTitle(t, engine, name, isUnnamed)}
      // Whom to look for on the page, while there is one to look at.
      description={isUnnamed ? !isDone && !hasFailed && t('engine.auth.confirmWho') : whose}
    >
      {(close) => (
        <div className={styles.body}>
          {isDone ? (
            <EngineDone engine={engine} isUnnamed={isUnnamed} email={state.email} />
          ) : isRunning ? (
            <EngineSteps
              engine={engine}
              signIn={signIn}
              onCancel={() => {
                signIn.cancel();
                close();
              }}
            />
          ) : hasFailed ? (
            <EngineOutcome
              instance={id}
              engine={engine}
              signIn={signIn}
              onOpenDesktop={() => {
                close();
                sides.beforeDesktop(desktop.open);
              }}
              onCancel={close}
            />
          ) : (
            <div className={styles.starting}>
              <Spinner />
            </div>
          )}
        </div>
      )}
    </Sheet>
  );
}
