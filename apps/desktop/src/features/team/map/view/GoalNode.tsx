import { Check } from 'lucide-react';
import { type CSSProperties, memo } from 'react';
import { useTranslation } from 'react-i18next';
import { TITLE_WIDTH } from '../layout/goalShape';
import { nodeKey } from '../layout/scene';
import type { MotionField } from '../motion/MotionField';
import labels from './Labels.module.css';
import marks from './Marks.module.css';
import { paintAnchor, paintFade, paintMark } from './paint';
import { usePaint } from './useMapMotion';

interface GoalMarkProps {
  field: MotionField;
  goalKey: string;
  radius: number;
  orbit: number;
  /** Done, as a share of every task but the cancelled ones. */
  progress: number;
  isFinished: boolean;
  isFocused: boolean;
}

/** A goal: a planet whose rim fills as its tasks are done, on the faint orbit its tasks ride. */
export const GoalMark = memo(function GoalMark({
  field,
  goalKey,
  radius,
  orbit,
  progress,
  isFinished,
  isFocused,
}: GoalMarkProps) {
  const key = nodeKey.goal(goalKey);
  const ref = usePaint(field, key, paintMark);
  const rim = 2 * Math.PI * radius;
  return (
    <g
      ref={ref}
      className={marks.goal}
      data-node={key}
      data-finished={isFinished || undefined}
      data-focused={isFocused || undefined}
    >
      <circle className={marks.orbit} r={orbit} />
      <circle className={marks.hit} r={radius + 8} />
      <circle className={marks.planet} r={radius} />
      <circle className={marks.track} r={radius} />
      {progress > 0 && (
        <circle
          className={marks.progress}
          r={radius}
          transform="rotate(-90)"
          strokeDasharray={`${rim * progress} ${rim}`}
        />
      )}
      <circle className={marks.halo} r={radius + 5} />
    </g>
  );
});

interface GoalLabelProps {
  field: MotionField;
  goalKey: string;
  title: string;
  titleTop: number;
  done: number;
  total: number;
  running: number;
  needsYou: number;
  isFinished: boolean;
  /** The keyboard is on it: the whole title shows. */
  isFocused: boolean;
  /** Said under the title instead of the counts, as the finished goals' group does. */
  hint?: string;
}

/** What sits in and under a planet: how much is done, the conversation's title, what runs. */
export const GoalLabel = memo(function GoalLabel({
  field,
  goalKey,
  title,
  titleTop,
  done,
  total,
  running,
  needsYou,
  isFinished,
  isFocused,
  hint,
}: GoalLabelProps) {
  const { t } = useTranslation();
  const key = nodeKey.goal(goalKey);
  const anchor = usePaint(field, key, paintAnchor);
  const fade = usePaint(field, key, paintFade);
  return (
    <div ref={anchor} className={labels.anchor}>
      <div className={labels.core} data-finished={isFinished || undefined}>
        {total === 0 ? (
          '–'
        ) : isFinished ? (
          <Check size={14} strokeWidth={2} aria-hidden="true" />
        ) : (
          t('teamMap.goal.progress', { done, total })
        )}
      </div>
      <div
        ref={fade}
        className={labels.goalTitle}
        data-node={key}
        data-focused={isFocused || undefined}
        style={{ '--_top': `${titleTop}px`, '--_width': `${TITLE_WIDTH}px` } as CSSProperties}
        title={title}
      >
        <div className={labels.goalName}>{title}</div>
        <div className={labels.goalMeta}>
          {hint ? (
            <span className={labels.fact}>{hint}</span>
          ) : isFinished ? (
            <span className={labels.fact}>
              {t(total === 0 ? 'teamMap.goal.cancelled' : 'teamMap.goal.finished')}
            </span>
          ) : (
            <>
              {running > 0 && (
                <span className={labels.fact} data-tone="running">
                  {t('teamMap.summary.running', { count: running })}
                </span>
              )}
              {needsYou > 0 && (
                <span className={labels.fact} data-tone="needsYou">
                  {t('teamMap.summary.needsYou', { count: needsYou })}
                </span>
              )}
              {running === 0 && needsYou === 0 && (
                <span className={labels.fact}>{t('teamMap.summary.done', { done, total })}</span>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  );
});
