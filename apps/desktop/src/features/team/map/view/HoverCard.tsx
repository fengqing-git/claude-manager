import { useLayoutEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useStateWord } from '@/features/claudeChat/team/JobStateChip';
import type { TeamJob } from '@/ipc/types';
import { formatDuration } from '@/lib/format';
import { useNow } from '@/lib/useFormat';
import { CollaboratorFace } from '../../CollaboratorFace';
import { useCollaborator } from '../../collaborator';
import { elapsedMs, isWorking } from '../../jobState';
import { asksOf } from '../../question/question';
import { useOutcomeLine } from '../../rowText';
import { nodeKey } from '../layout/scene';
import type { MapFamily } from '../mapModel';
import { CAMERA, toScreen, type Viewport } from '../motion/camera';
import type { MotionField } from '../motion/MotionField';
import styles from './HoverCard.module.css';

const GAP = 14;
const EDGE = 10;

/**
 * What a dot stands for, floating beside it: the task, who does it, its state and step, for how
 * long, how many files. It is drawn over the map, so nothing under it moves. The state wears
 * the map's own tone for it, never Claude's orange.
 */
export function HoverCard({
  field,
  job,
  family,
  viewport,
}: {
  field: MotionField;
  job: TeamJob;
  family: MapFamily;
  /** The map's size, as the view last measured it. */
  viewport: () => Viewport;
}) {
  const { t } = useTranslation();
  const word = useStateWord();
  const card = useRef<HTMLDivElement>(null);
  const collaborator = useCollaborator(job);
  const outcome = useOutcomeLine(job);
  const isRunning = isWorking(job.state);
  const now = useNow(1000, isRunning);
  const hasRun = Boolean(job.runStartedAt) || isRunning;
  const hasWorker = Boolean(job.helper || job.agent);

  // Placed on every frame the view or the dot moves, from sizes measured only when they change.
  useLayoutEffect(() => {
    const element = card.current;
    if (!element) return;
    const size = { width: element.offsetWidth, height: element.offsetHeight };
    const observer = new ResizeObserver(([entry]) => {
      const box = entry?.borderBoxSize?.[0];
      if (box) Object.assign(size, { width: box.inlineSize, height: box.blockSize });
      place();
    });
    const place = () => {
      const pose = field.pose(nodeKey.task(job.id));
      const view = field.pose(CAMERA);
      if (!pose || !view) return;
      const area = viewport();
      const at = toScreen(view, pose);
      const reach = (6 + 4) * view.scale + GAP;
      const fitsRight = at.x + reach + size.width <= area.width - EDGE;
      const left = fitsRight ? at.x + reach : Math.max(EDGE, at.x - reach - size.width);
      const top = Math.min(
        Math.max(EDGE, at.y - size.height / 2),
        Math.max(EDGE, area.height - size.height - EDGE),
      );
      element.style.transform = `translate(${Math.round(left)}px, ${Math.round(top)}px)`;
      element.dataset.side = fitsRight ? 'right' : 'left';
    };
    place();
    observer.observe(element);
    const stop = field.onFrame(place);
    return () => {
      stop();
      observer.disconnect();
    };
  }, [field, job.id, viewport]);

  return (
    <div ref={card} className={styles.card} aria-hidden="true">
      <div className={styles.title}>{job.title}</div>
      <div className={styles.who}>
        <CollaboratorFace collaborator={collaborator} size="small" />
        <span className={styles.name}>
          {hasWorker ? collaborator.name : t('teamMap.task.nobody')}
        </span>
      </div>
      <div className={styles.state}>
        <span className={styles.chip} data-family={family}>
          {word(job.state, asksOf(job))}
        </span>
        {hasRun && <span className={styles.time}>{formatDuration(elapsedMs(job, now), t)}</span>}
      </div>
      {outcome.text && (
        <div className={styles.line} data-tone={outcome.tone}>
          {outcome.text}
        </div>
      )}
      <div className={styles.meta}>
        {job.changedFiles !== undefined && (
          <span>{t('team.card.changedFiles', { count: job.changedFiles })}</span>
        )}
        <span className={styles.hint}>{t('teamMap.task.open')}</span>
      </div>
    </div>
  );
}
