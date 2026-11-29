import { memo } from 'react';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import type { Instance } from '@/ipc/types';
import { CENTRE_RADIUS } from '../layout/orbitLayout';
import { nodeKey } from '../layout/scene';
import type { LeaderMap } from '../mapModel';
import type { MotionField } from '../motion/MotionField';
import labels from './Labels.module.css';
import marks from './Marks.module.css';
import { paintAnchor, paintFade, paintMark } from './paint';
import { usePaint } from './useMapMotion';

export const CentreMark = memo(function CentreMark({ field }: { field: MotionField }) {
  const ref = usePaint(field, nodeKey.centre, paintMark);
  return (
    <g ref={ref} data-node={nodeKey.centre}>
      <circle className={marks.sun} r={CENTRE_RADIUS + 8} />
    </g>
  );
});

/** The main account at the heart of its map, with how its tasks stand in one line. */
export const CentreCard = memo(function CentreCard({
  field,
  instance,
  name,
  running,
  needsYou,
  done,
  total,
}: {
  field: MotionField;
  instance: Pick<Instance, 'id' | 'name' | 'color' | 'avatar'> | null;
  name: string;
} & Pick<LeaderMap, 'running' | 'needsYou' | 'done' | 'total'>) {
  const { t } = useTranslation();
  const anchor = usePaint(field, nodeKey.centre, paintAnchor);
  const fade = usePaint(field, nodeKey.centre, paintFade);
  return (
    <div ref={anchor} className={labels.anchor}>
      <div className={labels.centreFace}>
        {instance && <AccountAvatar instance={instance} size="xlarge" />}
      </div>
      <div ref={fade} className={labels.centreText}>
        <div className={labels.centreName}>{name}</div>
        <div className={labels.centreLine}>
          <span className={labels.fact} data-tone={running > 0 ? 'running' : undefined}>
            {t('teamMap.summary.running', { count: running })}
          </span>
          {needsYou > 0 && (
            <span className={labels.fact} data-tone="needsYou">
              {t('teamMap.summary.needsYou', { count: needsYou })}
            </span>
          )}
          <span className={labels.fact}>{t('teamMap.summary.done', { done, total })}</span>
        </div>
      </div>
    </div>
  );
});
