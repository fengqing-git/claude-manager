import { Clock, Pause } from 'lucide-react';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { AgentGlyph } from '@/features/team/AgentGlyph';
import type { HostAgent, InstanceView, TeamMemberRef } from '@/ipc/types';
import { Avatar } from '@/ui/Avatar';
import { classNames } from '@/ui/classNames';
import type { SeatState } from './lineupModel';
import styles from './SeatFace.module.css';

export type SeatFaceSize = 'legend' | 'small' | 'medium' | 'large';

/**
 * A member's face as 陣容 draws it: an account round, an agent on its rounded tile, ringed by how
 * it stands. Working breathes softly (still when motion is reduced), resting carries a clock and
 * paused a pause mark. Decorative: the card says its name and state.
 */
export function SeatFace({
  worker,
  name,
  instances,
  agents,
  state = 'idle',
  size = 'large',
  fill,
  className,
}: {
  worker: TeamMemberRef | null;
  name: string;
  instances: readonly InstanceView[] | undefined;
  agents: readonly HostAgent[] | undefined;
  state?: SeatState;
  size?: SeatFaceSize;
  /** A plain disc of this color where there is no one, as in the legend. */
  fill?: string;
  className?: string;
}) {
  let face: React.ReactNode = null;
  if (worker && 'account' in worker) {
    const view = instances?.find((candidate) => candidate.instance.id === worker.account);
    face = view ? (
      <AccountAvatar instance={view.instance} size="large" className={styles.avatar} />
    ) : (
      <Avatar name={name} color="graphite" size="large" className={styles.avatar} />
    );
  } else if (worker) {
    const agent = agents?.find((candidate) => candidate.id === worker.agent);
    face = (
      <AgentGlyph
        kind={agent?.kind ?? null}
        cli={agent?.cli}
        size="large"
        className={styles.glyph}
      />
    );
  }
  const badge = size !== 'legend' && (state === 'resting' || state === 'paused');
  return (
    <span
      className={classNames(styles.face, className)}
      data-size={size}
      data-state={state}
      data-agent={worker && 'agent' in worker ? '' : undefined}
      style={fill ? { background: fill } : undefined}
      aria-hidden="true"
    >
      {face}
      {badge && (
        <span className={styles.badge} data-badge={state}>
          {state === 'resting' ? (
            <Clock strokeWidth={2.4} aria-hidden="true" />
          ) : (
            <Pause strokeWidth={2.4} aria-hidden="true" />
          )}
        </span>
      )}
    </span>
  );
}
