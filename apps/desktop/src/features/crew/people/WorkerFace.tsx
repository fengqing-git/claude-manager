import type { CSSProperties } from 'react';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useHostAgents, useInstances } from '@/ipc/queries';
import type { TeamMemberRef } from '@/ipc/types';
import { Avatar } from '@/ui/Avatar';
import { classNames } from '@/ui/classNames';
import { AgentGlyph } from './AgentGlyph';
import styles from './WorkerFace.module.css';

/** How an account or agent stands, as the small dot on its face says. */
export type FaceDot = 'ready' | 'working' | 'resting' | 'unavailable';

/**
 * Who does a card's work: an account's avatar, or an agent's app icon. Decorative: the name sits
 * beside it.
 */
export function WorkerFace({
  worker,
  name,
  size = 16,
  dot,
  className,
}: {
  worker: TeamMemberRef;
  name: string;
  /** In pixels. */
  size?: number;
  dot?: FaceDot;
  className?: string;
}) {
  const { data: instances } = useInstances();
  const { data: agents } = useHostAgents();
  let face: React.ReactNode;
  if ('account' in worker) {
    const view = instances?.find((each) => each.instance.id === worker.account);
    face = view ? (
      <AccountAvatar instance={view.instance} className={styles.part} />
    ) : (
      <Avatar name={name} color="graphite" className={styles.part} />
    );
  } else {
    const agent = agents?.find((each) => each.id === worker.agent);
    face = <AgentGlyph kind={agent?.kind ?? null} cli={agent?.cli} className={styles.part} />;
  }
  return (
    <span
      className={classNames(styles.face, className)}
      style={{ '--_face': `${size}px` } as CSSProperties}
      aria-hidden="true"
    >
      {face}
      {dot && <span className={styles.dot} data-dot={dot} />}
    </span>
  );
}
