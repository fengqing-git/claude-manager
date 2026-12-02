import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useAccountDesktop } from '@/features/accounts/desktop/useAccountDesktop';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { useInstanceById } from '@/ipc/queries';
import type { ClaudeEngine, InstanceId, InstanceView } from '@/ipc/types';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import { useEngineSignIn } from './authorizations';
import { EngineDone, EngineOutcome } from './EngineOutcome';
import styles from './EngineSignInSheet.module.css';
import { EngineSteps } from './EngineSteps';
import { enginesOf } from './engineModel';

/** Long enough to read that it went well. */
const DONE_MS = 1200;

/**
 * Signing Claude Code in to one of an account's engines, asked for anywhere else than in the
 * conversation itself: a member card, a goal that waits, the engine menu. It starts at once.
 */
export function EngineSignInSheet({
  instanceId,
  engine,
  onDone,
  ...props
}: ModalProps & { instanceId: InstanceId; engine: ClaudeEngine; onDone?: () => void }) {
  const view = useInstanceById(instanceId);
  if (!view) return null;
  return <SignInSheet {...props} view={view} engine={engine} onDone={onDone} />;
}

function SignInSheet({
  view,
  engine,
  onDone,
  isOpen,
  onOpenChange,
}: ModalProps & { view: InstanceView; engine: ClaudeEngine; onDone?: () => void }) {
  const { t } = useTranslation();
  const { id } = view.instance;
  const signIn = useEngineSignIn(id, engine);
  const desktop = useAccountDesktop(id);
  const sides = useBothSides(view);
  const state = signIn.authorization?.state;
  const isDone = state?.kind === 'done';
  const email = signIn.authorization?.email ?? enginesOf(view.status)[engine].email;

  // Asked for by opening it; one under way goes on.
  const isAsked = useRef(false);
  const { start, isRunning } = signIn;
  useEffect(() => {
    if (isAsked.current || !isOpen) return;
    isAsked.current = true;
    if (!isRunning) start();
  }, [isOpen, isRunning, start]);

  const finished = useRef(onDone);
  finished.current = onDone;
  useEffect(() => {
    if (!isDone) return;
    finished.current?.();
    const timer = setTimeout(() => onOpenChange(false), DONE_MS);
    return () => clearTimeout(timer);
  }, [isDone, onOpenChange]);

  return (
    <Sheet
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      size="small"
      // A click beside it must not lose the page someone is signing in on.
      isDismissable={false}
      leading={<AccountAvatar instance={view.instance} size="medium" />}
      title={t(engine === 'cli' ? 'engine.auth.titleCli' : 'engine.auth.titleDesktop')}
      description={email}
    >
      {(close) => (
        <div className={styles.body}>
          {isDone ? (
            <EngineDone engine={engine} email={state.email} />
          ) : isRunning ? (
            <EngineSteps
              instance={id}
              engine={engine}
              signIn={signIn}
              onCancel={() => {
                signIn.cancel();
                close();
              }}
            />
          ) : signIn.error || (state && state.kind !== 'cancelled') ? (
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
