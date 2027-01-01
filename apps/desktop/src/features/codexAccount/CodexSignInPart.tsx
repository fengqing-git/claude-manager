import type { TFunction } from 'i18next';
import { CircleUser, KeyRound } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { SignInFlow, SignInRow } from '@/features/accounts/settings/providers/SignInRow';
import { signInKindText } from '@/features/engines/engineText';
import type { InstanceView } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { Button } from '@/ui/Button';
import { SettingsPart } from '@/ui/SettingsPart';
import { AboutCodex } from './AboutCodex';
import { CodexSignInFailure } from './CodexSignInFailure';
import styles from './CodexSignInPart.module.css';
import { CodexSteps } from './CodexSteps';
import { awaitsCodexSignIn, codexStage, codexStatusOf, isOwnService } from './codexModel';
import { planName } from './codexText';
import type { CodexSignInFlow } from './useCodexSignIn';

/** What stands in the place of a name; null where the rest of the row says enough. */
function namelessText(t: TFunction, view: InstanceView): string | null {
  const { signIn } = codexStatusOf(view);
  if (signIn.kind === 'leftBehind') return t('codex.account.leftBehind');
  if (isOwnService(signIn)) return t('codex.account.with.ownService');
  if (signIn.kind === 'signedIn' || awaitsCodexSignIn(view)) return null;
  // Its settings may name a service by now, which needs no sign-in: that shows once it starts.
  if (codexStage(view) === 'down') return t('codex.account.state.unsure');
  return t('codex.account.with.later');
}

/** Whose sign-in Codex works with, and signing in right there. */
export function CodexSignInPart({
  view,
  signIn,
  action,
}: {
  view: InstanceView;
  signIn: CodexSignInFlow;
  action?: ReactNode;
}) {
  const { t } = useTranslation();
  const stage = codexStage(view);
  const { signIn: known } = codexStatusOf(view);
  const isKey = known.kind === 'signedIn' && known.isKey === true;
  const email = known.kind === 'signedIn' || known.kind === 'ended' ? known.email : undefined;
  const plan = known.kind === 'signedIn' && known.plan ? planName(known.plan) : undefined;
  const isSigningIn = signIn.step !== null;
  const canSignIn = awaitsCodexSignIn(view);
  const isOwn = isOwnService(known);
  const who = [email, plan].filter(Boolean).join(' · ');
  return (
    <SettingsPart
      title={t('accountSettings.provider.signIn')}
      info={<AboutCodex />}
      action={action}
    >
      <SignInRow
        icon={isKey ? KeyRound : CircleUser}
        name={isKey ? signInKindText(t, 'api') : t('codex.account.with.chatgpt')}
        lines={[who || namelessText(t, view)]}
        state={
          stage === 'signedIn' ? { text: t('codex.account.state.signedIn'), tone: 'ok' } : null
        }
        below={
          <>
            {isOwn && <p className={styles.note}>{t('codex.account.with.backToChatgpt')}</p>}
            <Collapse isOpen={isSigningIn}>
              <SignInFlow>
                <CodexSteps view={view} signIn={signIn} onCancel={signIn.cancel} />
              </SignInFlow>
            </Collapse>
            {/* While it does not start, that is what a sign-in failed for: said once, below. */}
            <Collapse isOpen={signIn.error !== null && stage !== 'down' && !isOwn}>
              <SignInFlow>
                <CodexSignInFailure view={view} signIn={signIn} onCancel={signIn.cancel} />
              </SignInFlow>
            </Collapse>
          </>
        }
      >
        {canSignIn && !isSigningIn && !signIn.error && (
          <Button
            size="small"
            variant={stage === 'unsure' ? 'secondary' : 'primary'}
            onPress={() => signIn.start('browser')}
          >
            {t(stage === 'ended' ? 'codex.account.signIn.again' : 'codex.account.signIn.button')}
          </Button>
        )}
      </SignInRow>
    </SettingsPart>
  );
}
