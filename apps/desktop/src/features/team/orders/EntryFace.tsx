import { UsersRound } from 'lucide-react';
import type { HostAgentKind } from '@/ipc/types';
import { AgentGlyph } from '../AgentGlyph';
import { CollaboratorFace } from '../CollaboratorFace';
import styles from './EntryFace.module.css';
import type { EligibleEntry } from './eligibility';
import { ACCOUNT_KIND } from './orderModel';

/** A face for one entry of a task's eligibility: whose it is, or the kind's own mark. */
export function EntryFace({
  entry,
  size = 'tiny',
}: {
  entry: EligibleEntry;
  size?: 'tiny' | 'small';
}) {
  if (entry.type === 'who') {
    return <CollaboratorFace collaborator={entry.collaborator} size={size} />;
  }
  if (entry.key === ACCOUNT_KIND) {
    return (
      <span className={styles.accounts} data-size={size} aria-hidden="true">
        <UsersRound />
      </span>
    );
  }
  return <AgentGlyph kind={entry.key as HostAgentKind} size={size} />;
}
