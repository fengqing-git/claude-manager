import type { CrewMember, CrewTask } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import type { LineTone } from '../model/words';
import { MemberAvatar } from './MemberAvatar';
import styles from './TaskFace.module.css';
import { WorkerFace } from './WorkerFace';

/**
 * Who does a task: its member card's tile with the account or agent behind it at the corner, and
 * a quiet ring in the tone of how it goes. A card that is gone leaves its worker's own face.
 * Decorative: the name is beside it.
 */
export function TaskFace({
  project,
  member,
  task,
  size = 30,
  tone,
  className,
}: {
  project: string;
  member: CrewMember | undefined;
  task: Pick<CrewTask, 'worker' | 'workerName'>;
  /** The tile's side, in pixels. */
  size?: number;
  tone?: LineTone;
  className?: string;
}) {
  return (
    <span className={classNames(styles.face, className)} data-tone={tone} aria-hidden="true">
      {member ? (
        <>
          <MemberAvatar project={project} member={member} size={size} className={styles.tile} />
          <WorkerFace
            worker={task.worker}
            name={task.workerName}
            size={size >= 36 ? 16 : 13}
            className={styles.worker}
          />
        </>
      ) : (
        <WorkerFace worker={task.worker} name={task.workerName} size={size} />
      )}
    </span>
  );
}
