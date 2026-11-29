import { type CSSProperties, memo } from 'react';
import { useTranslation } from 'react-i18next';
import type { TeamJob } from '@/ipc/types';
import { CollaboratorFace } from '../../CollaboratorFace';
import { useCollaborator } from '../../collaborator';
import { LABEL_TEXT_MAX, type LabelSide, RUNNING_RING } from '../layout/goalShape';
import { nodeKey } from '../layout/scene';
import type { MapFamily } from '../mapModel';
import type { MotionField } from '../motion/MotionField';
import labels from './Labels.module.css';
import marks from './Marks.module.css';
import { paintAnchor, paintLabel, paintTaskMark } from './paint';
import { usePaint } from './useMapMotion';

/** Where a hand can press a dot: much larger than the dot. */
const HIT_RADIUS = 11;

interface TaskMarkProps {
  field: MotionField;
  id: string;
  family: MapFamily;
  radius: number;
  isActive: boolean;
  isFocused: boolean;
}

/**
 * A task's mark in its family's tone, with a shape of its own so it reads without color too:
 * a dot for work under way (with a thin ring), a bullseye for what waits on the person, a
 * diamond for a failure, a rounded square for a review, a triangle for changes asked for, an
 * open ring for what waits its turn.
 */
function Glyph({ family, radius }: { family: MapFamily; radius: number }) {
  switch (family) {
    case 'failed': {
      const side = radius * 1.55;
      return (
        <rect
          className={marks.dot}
          x={-side / 2}
          y={-side / 2}
          width={side}
          height={side}
          rx={0.8}
          transform="rotate(45)"
        />
      );
    }
    case 'review': {
      const side = radius * 1.65;
      return (
        <rect
          className={marks.dot}
          x={-side / 2}
          y={-side / 2}
          width={side}
          height={side}
          rx={1.6}
        />
      );
    }
    case 'changes': {
      const reach = radius * 1.25;
      const corner = (degrees: number) =>
        `${(reach * Math.cos((degrees * Math.PI) / 180)).toFixed(2)},${(reach * Math.sin((degrees * Math.PI) / 180)).toFixed(2)}`;
      return (
        <polygon
          className={marks.dot}
          points={[-90, 30, 150].map(corner).join(' ')}
          strokeLinejoin="round"
        />
      );
    }
    case 'needsYou':
      return (
        <>
          <circle className={marks.bullseye} r={radius - 0.8} />
          <circle className={marks.dot} r={radius * 0.42} />
        </>
      );
    case 'queued':
    case 'paused':
      return <circle className={marks.dot} r={radius - 0.75} />;
    default:
      return <circle className={marks.dot} r={radius} />;
  }
}

/** A task on the map: its mark, and a thin ring while its worker is busy on it. */
export const TaskMark = memo(function TaskMark({
  field,
  id,
  family,
  radius,
  isActive,
  isFocused,
}: TaskMarkProps) {
  const key = nodeKey.task(id);
  const ref = usePaint(field, key, paintTaskMark);
  return (
    <g
      ref={ref}
      className={marks.task}
      data-node={key}
      data-family={family}
      data-focused={isFocused || undefined}
    >
      <circle className={marks.hit} r={HIT_RADIUS} />
      <circle className={marks.halo} r={radius + RUNNING_RING + 3} />
      {(isActive || family === 'running') && (
        <circle className={marks.ring} r={radius + RUNNING_RING} />
      )}
      {/* A new state's shape takes over with a small pop, never a bare swap. */}
      <g key={family} className={marks.glyph}>
        <Glyph family={family} radius={radius} />
      </g>
    </g>
  );
});

interface TaskLabelProps {
  field: MotionField;
  job: TeamJob;
  side: LabelSide;
  radius: number;
}

/** A running task's title beside its dot, with the face of whoever is doing it. */
export const TaskLabel = memo(function TaskLabel({ field, job, side, radius }: TaskLabelProps) {
  const key = nodeKey.task(job.id);
  const ref = usePaint(field, key, paintLabel);
  const collaborator = useCollaborator(job);
  return (
    <div ref={ref} className={labels.anchor}>
      <div
        className={labels.taskLabel}
        data-node={key}
        data-side={side}
        style={
          {
            '--_reach': `${radius + RUNNING_RING + 5}px`,
            '--_max': `${LABEL_TEXT_MAX}px`,
          } as CSSProperties
        }
      >
        <CollaboratorFace collaborator={collaborator} size="tiny" />
        <span className={labels.taskTitle}>{job.title}</span>
      </div>
    </div>
  );
});

/** A goal's waiting tasks past the few it draws, as one quiet count; pressing it opens the goal. */
export const MoreCounter = memo(function MoreCounter({
  field,
  goalKey,
  count,
}: {
  field: MotionField;
  goalKey: string;
  count: number;
}) {
  const { t } = useTranslation();
  const ref = usePaint(field, nodeKey.counter(goalKey), paintAnchor);
  return (
    <div ref={ref} className={labels.anchor}>
      <div className={labels.counter} data-node={nodeKey.goal(goalKey)}>
        {t('teamMap.goal.more', { count })}
      </div>
    </div>
  );
});
