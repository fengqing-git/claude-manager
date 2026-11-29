import { ChevronDown, ChevronUp } from 'lucide-react';
import { type CSSProperties, memo } from 'react';
import { useTranslation } from 'react-i18next';
import type { TeamJob } from '@/ipc/types';
import { CollaboratorFace } from '../../CollaboratorFace';
import { useCollaborator } from '../../collaborator';
import { useOutcomeLine } from '../../rowText';
import { PILL_SHORT, PILL_TALL, PILL_WIDTH } from '../layout/mindLayout';
import { nodeKey } from '../layout/scene';
import type { MapFamily } from '../mapModel';
import type { MotionField } from '../motion/MotionField';
import { paintPill } from './paint';
import styles from './TaskPill.module.css';
import { usePaint } from './useMapMotion';

interface TaskPillProps {
  field: MotionField;
  job: TeamJob;
  family: MapFamily;
  isEnded: boolean;
  isFocused: boolean;
}

/** A task once its goal is open: its title, who does it, and what it is doing or came to. */
export const TaskPill = memo(function TaskPill({
  field,
  job,
  family,
  isEnded,
  isFocused,
}: TaskPillProps) {
  const key = nodeKey.task(job.id);
  const ref = usePaint(field, key, paintPill);
  const collaborator = useCollaborator(job);
  const outcome = useOutcomeLine(job);
  const height = isEnded ? PILL_SHORT : PILL_TALL;
  const hasWorker = Boolean(job.helper || job.agent);
  return (
    <div
      ref={ref}
      className={styles.pill}
      data-node={key}
      data-family={family}
      data-ended={isEnded || undefined}
      data-focused={isFocused || undefined}
      data-height={height}
      style={{ '--_height': `${height}px`, '--_width': `${PILL_WIDTH}px` } as CSSProperties}
    >
      <span className={styles.dot} aria-hidden="true">
        {(family === 'done' || family === 'cancelled') && (
          <svg viewBox="0 0 10 10" width="10" height="10" aria-hidden="true">
            <path d={family === 'done' ? 'm2.6 5.2 1.6 1.6 3.2-3.4' : 'M3.2 5h3.6'} />
          </svg>
        )}
      </span>
      <span className={styles.body}>
        <span className={styles.title}>{job.title}</span>
        {!isEnded && (
          <span className={styles.line} data-tone={outcome.tone}>
            {outcome.text}
          </span>
        )}
      </span>
      {hasWorker && (
        <span className={styles.face}>
          <CollaboratorFace collaborator={collaborator} size="small" />
        </span>
      )}
    </div>
  );
});

/** The ended tasks folded into one pill, or the pill that folds them back. */
export const FoldPill = memo(function FoldPill({
  field,
  count,
  isOpen,
  isFocused,
}: {
  field: MotionField;
  count: number;
  isOpen: boolean;
  isFocused: boolean;
}) {
  const { t } = useTranslation();
  const ref = usePaint(field, nodeKey.fold, paintPill);
  const Chevron = isOpen ? ChevronUp : ChevronDown;
  return (
    <div
      ref={ref}
      className={styles.pill}
      data-node={nodeKey.fold}
      data-fold
      data-ended
      data-focused={isFocused || undefined}
      data-height={PILL_SHORT}
      style={{ '--_height': `${PILL_SHORT}px`, '--_width': `${PILL_WIDTH}px` } as CSSProperties}
    >
      <span className={styles.dot} aria-hidden="true" />
      <span className={styles.body}>
        <span className={styles.title}>
          {isOpen ? t('teamMap.pill.hide') : t('teamMap.pill.ended', { count })}
        </span>
      </span>
      <Chevron className={styles.chevron} size={14} strokeWidth={1.75} aria-hidden="true" />
    </div>
  );
});
