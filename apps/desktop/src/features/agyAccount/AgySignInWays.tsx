import { CircleUser, KeyRound } from 'lucide-react';
import { useLayoutEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { SignInFlow, SignInRow } from '@/features/accounts/settings/providers/SignInRow';
import { useKeptFocus } from '@/features/codexAccount/useKeptFocus';
import { signInKindText } from '@/features/engines/engineText';
import type { InstanceView } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { Button } from '@/ui/Button';
import { AgyKeyForm } from './AgyKeyForm';
import { AgyRisks } from './AgyRisks';
import { AgySignInFailure } from './AgySignInFailure';
import { AgySteps } from './AgySteps';
import { agyProblem, agyStage, agyStatusOf, canSignIn } from './agyModel';
import { agyProblemState } from './agyText';
import type { AgySignInFlow } from './useAgySignIn';

export type Unfolded = 'key' | 'risks';

/**
 * The two ways to sign an account's Antigravity in, the one in use said on its row: with an API
 * key, which comes first, or with a Google account, after what Google has done to some of those.
 */
export function AgySignInWays({
  view,
  signIn,
  opensAt,
  onUnfold,
  onStored,
}: {
  view: InstanceView;
  signIn: AgySignInFlow;
  /** Unfolded from the start: whoever comes for the key is at its field at once. */
  opensAt?: Unfolded | undefined;
  onUnfold?: ((unfolded: Unfolded | null) => void) | undefined;
  /** A key went into the sandbox from here. */
  onStored?: () => void;
}) {
  const { t } = useTranslation();
  const [unfolded, setUnfolded] = useState<Unfolded | null>(
    opensAt && canSignIn(view) ? opensAt : null,
  );
  const keyButton = useRef<HTMLButtonElement>(null);
  const googleButton = useRef<HTMLButtonElement>(null);
  const goBackTo = useRef<Unfolded | null>(null);
  const stage = agyStage(view);
  const { signIn: known } = agyStatusOf(view);
  const isRunning = signIn.step !== null;
  const hasFailed = signIn.error !== null;
  const isKey = stage === 'apiKey';
  const isGoogle = stage === 'account' || stage === 'ended';
  const isIdle = canSignIn(view) && !isRunning && !hasFailed;
  const kept = useKeptFocus<HTMLDivElement>(
    [stage, unfolded, signIn.step?.kind, hasFailed].join(' '),
  );

  const show = (next: Unfolded | null) => {
    goBackTo.current = next === null ? unfolded : null;
    setUnfolded(next);
    onUnfold?.(next);
  };
  // What was put aside leaves the keyboard at the button that had brought it.
  useLayoutEffect(() => {
    if (unfolded !== null || goBackTo.current === null) return;
    const button = goBackTo.current === 'key' ? keyButton : googleButton;
    goBackTo.current = null;
    button.current?.focus({ preventScroll: true });
  }, [unfolded]);

  const state = agyProblemState(t, view) ?? {
    text: t(`agy.account.state.${stage === 'ended' ? 'ended' : 'signedIn'}`),
    tone: stage === 'ended' ? ('warn' as const) : ('ok' as const),
  };
  const who =
    known.kind === 'account' || known.kind === 'ended'
      ? [known.email, known.kind === 'account' ? known.plan : undefined].filter(Boolean).join(' · ')
      : '';
  const stored =
    known.kind === 'apiKey' &&
    (known.host ? t('agy.account.key.toHost', { host: known.host }) : t('agy.account.key.direct'));
  const isKeyWrong = isKey && agyProblem(view)?.kind === 'keyRefused';
  return (
    <div {...kept.props}>
      <SignInRow
        icon={KeyRound}
        name={stored ? signInKindText(t, 'api') : t('agy.account.key.name')}
        lines={[stored || t('agy.account.key.pays')]}
        state={
          signIn.isSavingKey
            ? { text: t('agy.account.key.saving'), tone: 'off' }
            : isKey
              ? state
              : null
        }
        below={
          <Collapse isOpen={unfolded === 'key'}>
            <SignInFlow>
              <AgyKeyForm
                view={view}
                signIn={signIn}
                onStored={() => {
                  show(null);
                  onStored?.();
                }}
                onCancel={() => show(null)}
              />
            </SignInFlow>
          </Collapse>
        }
      >
        {isIdle && unfolded !== 'key' && !signIn.isSavingKey && (
          <Button
            ref={keyButton}
            size="small"
            variant={(isKey && !isKeyWrong) || stage === 'account' ? 'secondary' : 'primary'}
            onPress={() => show('key')}
          >
            {t(`agy.account.key.${isKey ? 'replace' : isGoogle ? 'use' : 'add'}`)}
          </Button>
        )}
      </SignInRow>
      <SignInRow
        icon={CircleUser}
        name={t('agy.account.google.name')}
        lines={[who || (isGoogle ? t('agy.account.who.unnamed') : t('agy.account.google.draws'))]}
        state={isGoogle && !isRunning ? state : null}
        below={
          <>
            <Collapse isOpen={unfolded === 'risks' && !isRunning}>
              <SignInFlow>
                <AgyRisks
                  hasKey={isKey}
                  onUseKey={() => show('key')}
                  onGoOn={() => {
                    setUnfolded(null);
                    onUnfold?.(null);
                    signIn.start('browser');
                  }}
                  onCancel={() => show(null)}
                />
              </SignInFlow>
            </Collapse>
            <Collapse isOpen={isRunning}>
              <SignInFlow>
                <AgySteps view={view} signIn={signIn} onCancel={signIn.cancel} />
              </SignInFlow>
            </Collapse>
            <Collapse isOpen={hasFailed && !isRunning}>
              <SignInFlow>
                <AgySignInFailure view={view} signIn={signIn} onCancel={signIn.cancel} />
              </SignInFlow>
            </Collapse>
          </>
        }
      >
        {isIdle && unfolded !== 'risks' && !signIn.isSavingKey && stage !== 'account' && (
          <Button
            ref={googleButton}
            size="small"
            aria-label={
              isKey || stage === 'ended'
                ? undefined
                : `${t('agy.account.google.name')}${t('common.listSeparator')}${t('agy.account.google.signIn')}`
            }
            onPress={() => show('risks')}
          >
            {stage === 'ended'
              ? t('agy.account.signIn.again')
              : t(`agy.account.google.${isKey ? 'use' : 'signIn'}`)}
          </Button>
        )}
      </SignInRow>
    </div>
  );
}
