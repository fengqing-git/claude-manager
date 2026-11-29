import { UserRound } from 'lucide-react';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { AgentGlyph } from './AgentGlyph';
import styles from './CollaboratorFace.module.css';
import type { Collaborator } from './collaborator';

/** An account's avatar or an agent's mark, the same size either way. Decorative. */
export function CollaboratorFace({
  collaborator,
  size = 'small',
}: {
  collaborator: Collaborator;
  size?: 'tiny' | 'small' | 'medium' | 'large';
}) {
  if (collaborator.kind === 'account') {
    return <AccountAvatar instance={collaborator.view.instance} size={size} />;
  }
  if (collaborator.kind === 'agent') {
    return (
      <AgentGlyph
        kind={collaborator.agent?.kind ?? null}
        cli={collaborator.agent?.cli}
        size={size}
      />
    );
  }
  return (
    <span className={styles.nobody} data-size={size} aria-hidden="true">
      <UserRound />
    </span>
  );
}
