import { ChevronDown, ChevronUp } from 'lucide-react';
import { type CSSProperties, useLayoutEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { Face } from '../card/Face';
import type { Standing } from '../card/NoticeCard';
import { useGuard } from '../card/useGuard';
import type { Card } from '../model/desk';
import { PILL } from '../model/pile';
import type { DeskActs } from '../useDesk';
import { nameOf } from '../words/who';
import { MOVE_MS, useGlide } from './motion';
import styles from './PileTop.module.css';

const FACES = 3;

export interface PileTopProps {
  /** From the pile's foot to its own. */
  y: number;
  /** The cards that don't show. */
  hidden: readonly Card[];
  /** How many notices don't, those the daemon still holds back among them. */
  count: number;
  isListing: boolean;
  standing: Standing;
  glides: boolean;
  acts: DeskActs;
  onWidth: (width: number) => void;
}

/** What tops the pile: how many more there are, or, over the list, the way back. */
export function PileTop(props: PileTopProps) {
  const { y, hidden, count, isListing, standing, glides, acts, onWidth } = props;
  const { t } = useTranslation();
  const place = useRef<HTMLDivElement>(null);
  useGlide(place, { y, height: PILL }, glides && standing.isShown);
  const stamp = standing.isShown ? `${standing.arrivals}|${y}|${isListing}` : null;
  const guard = useGuard(stamp, glides ? MOVE_MS : 0);
  // After every render: the words decide how wide it is.
  useLayoutEffect(() => {
    onWidth(place.current?.offsetWidth ?? 0);
  });
  return (
    <div className={styles.lane}>
      <div
        ref={place}
        {...guard}
        className={styles.top}
        style={{ '--y': `${y}px`, height: PILL } as CSSProperties}
      >
        {isListing ? (
          <>
            <button type="button" className={styles.pill} onClick={() => acts.list(false)}>
              <ChevronDown size={13} strokeWidth={2.4} className={styles.sign} aria-hidden="true" />
              {t('notices.fold')}
            </button>
            <button type="button" className={styles.pill} onClick={acts.putAllAway}>
              {t('notices.allAway')}
            </button>
          </>
        ) : (
          <button type="button" className={styles.pill} onClick={() => acts.list(true)}>
            <span className={styles.faces} aria-hidden="true">
              {hidden.slice(0, FACES).map(({ id, notice }) => (
                <Face
                  key={id}
                  source={notice.source}
                  name={nameOf(notice)}
                  size={18}
                  pictures={acts.pictures}
                  className={styles.face}
                />
              ))}
            </span>
            {t('notices.more', { count })}
            <ChevronUp size={13} strokeWidth={2.4} className={styles.sign} aria-hidden="true" />
          </button>
        )}
      </div>
    </div>
  );
}
