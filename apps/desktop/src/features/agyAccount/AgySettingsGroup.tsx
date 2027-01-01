import { useEffect, useRef, useState } from 'react';
import { useAskedForProvider } from '@/features/accounts/accountSettingsNavigation';
import type { ProviderSettingsProps } from '@/features/accounts/settings/providers/providerSettings';
import { buttonToStartAt } from '@/features/codexAccount/useKeptFocus';
import { Collapse } from '@/lib/motion/Collapse';
import { AgyChatsPart } from './AgyChatsPart';
import { AgyProblemNotice } from './AgyProblemNotice';
import styles from './AgySettingsGroup.module.css';
import { AgySignInPart } from './AgySignInPart';
import type { Unfolded } from './AgySignInWays';
import { AgyUsagePart } from './AgyUsagePart';
import { AgyVersionPart } from './AgyVersionPart';
import { AGY, agyProblem } from './agyModel';
import { useAgySignIn } from './useAgySignIn';

/**
 * Antigravity in an account's settings: what keeps it from working, what it is signed in with, how
 * much of its limits is used, how many conversations at once, and how its installation goes.
 */
export function AgySettingsGroup({ view, head, action }: ProviderSettingsProps) {
  const signIn = useAgySignIn(view);
  const card = useRef<HTMLDivElement>(null);
  /** Counts how often somebody asked for the key's field from the notice above it. */
  const [keyAsks, setKeyAsks] = useState(0);
  const [unfolded, setUnfolded] = useState<Unfolded | null>(null);
  // Asked for once more it would begin anew, without what is typed there.
  const canAskForKey = unfolded !== 'key' && signIn.step === null && !signIn.isSavingKey;
  const askForKey = () => {
    setKeyAsks((count) => count + 1);
    setUnfolded('key');
  };
  const asked = useAskedForProvider();
  const isAskedFor = asked?.provider === AGY && asked?.part === 'signIn';
  useEffect(() => {
    if (!isAskedFor) return;
    // Taller than the sheet at times, and what keeps it from working stands at its top.
    card.current?.scrollIntoView({ block: 'start' });
    buttonToStartAt(card.current)?.focus({ preventScroll: true });
  }, [isAskedFor]);
  return (
    <div ref={card}>
      {head}
      <Collapse isOpen={agyProblem(view) !== null}>
        <div className={styles.problem} role="status">
          <AgyProblemNotice view={view} onReplaceKey={canAskForKey ? askForKey : undefined} />
        </div>
      </Collapse>
      <AgySignInPart
        key={keyAsks}
        view={view}
        signIn={signIn}
        action={action}
        opensAt={keyAsks > 0 ? 'key' : undefined}
        onUnfold={setUnfolded}
      />
      <AgyUsagePart view={view} />
      <AgyChatsPart view={view} />
      <AgyVersionPart view={view} />
    </div>
  );
}
