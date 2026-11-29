import { Clock, Pause } from 'lucide-react';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { AgentGlyph } from '@/features/team/AgentGlyph';
import { useHostAgents, useInstances } from '@/ipc/queries';
import type { TeamMemberRef } from '@/ipc/types';
import { Avatar } from '@/ui/Avatar';
import { classNames } from '@/ui/classNames';
import type { WorkerTone } from '../model/workers';
import styles from './MemberFace.module.css';

export type FaceSize = 'tiny' | 'small' | 'medium' | 'large' | 'xlarge';

/**
 * A member's face: an account's avatar or an agent's mark, with a ring in the tone of how it
 * stands when one is given (working breathes softly, unless motion is reduced); a member that
 * does nothing now is drawn faint, and a resting or paused one can carry a small badge saying
 * which. Decorative: its name and state are said beside it.
 */
export function MemberFace({
  worker,
  name,
  size = 'small',
  tone,
  isFaint = false,
  badge,
  className,
}: {
  worker: TeamMemberRef;
  name: string;
  size?: FaceSize;
  tone?: WorkerTone;
  isFaint?: boolean;
  /** A resting member's clock, a paused one's pause mark, at the face's corner. */
  badge?: 'rest' | 'pause';
  className?: string;
}) {
  const { data: instances } = useInstances();
  const { data: agents } = useHostAgents();
  let face: React.ReactNode;
  if ('account' in worker) {
    const view = instances?.find((candidate) => candidate.instance.id === worker.account);
    face = view ? (
      <AccountAvatar instance={view.instance} size={size} />
    ) : (
      <Avatar name={name} color="graphite" size={size} />
    );
  } else {
    const agent = agents?.find((candidate) => candidate.id === worker.agent);
    face = (
      <AgentGlyph
        kind={agent?.kind ?? null}
        cli={agent?.cli}
        size={size === 'xlarge' ? 'large' : size}
        className={size === 'xlarge' ? styles.agentLarge : undefined}
      />
    );
  }
  return (
    <span
      className={classNames(styles.face, className)}
      data-size={size}
      data-kind={'account' in worker ? 'account' : 'agent'}
      data-tone={tone && tone !== 'idle' ? tone : undefined}
      data-faint={isFaint || undefined}
      aria-hidden="true"
    >
      {face}
      {badge && (
        <span className={styles.badge} data-badge={badge}>
          {badge === 'rest' ? (
            <Clock size={9} strokeWidth={2.4} />
          ) : (
            <Pause size={9} strokeWidth={2.4} />
          )}
        </span>
      )}
    </span>
  );
}
