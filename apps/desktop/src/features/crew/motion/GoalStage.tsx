import {
  type CSSProperties,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { motionDuration } from '@/lib/motion/tokens';
import styles from './GoalStage.module.css';
import { mayMove } from './motion';

/** How far a goal's conversation travels as it comes in or goes, before --motion-scale. */
const SHIFT_PX = 10;

interface Shown {
  key: string;
  order: number | null;
  /** Comes in from below (1), from above (-1), in place (0); null for what showed first. */
  from: number | null;
  /** Another is leaving as it comes: it waits for that one to be nearly gone. */
  isAfter: boolean;
}

interface Leaving {
  key: string;
  node: ReactNode;
  /** Goes up (-1), down (1) or fades where it is (0). */
  toward: number;
}

/** Up when the next one is further down the column, down when it is higher, else in place. */
function directionOf(from: number | null, to: number | null): number {
  if (from === null || to === null || from === to) return 0;
  return to > from ? -1 : 1;
}

/**
 * The middle of 對話, one goal at a time: when another goal opens, the one that showed steps
 * away quickly toward where the column leaves it while the new one settles in from the other
 * side, so the conversation never blinks empty or jumps. The leaving one stays a moment as it
 * was, out of reach of the keyboard and of assistive technology. Where nothing animates (tests,
 * less motion) the new one simply takes the place.
 */
export function GoalStage({
  stageKey,
  order,
  children,
}: {
  /** What shows: a goal, `new`, `legacy`, or the placeholder while the goals load. */
  stageKey: string;
  /** Where it stands in the goals column, top to bottom; null for no place (loading). */
  order: number | null;
  children: ReactNode;
}) {
  const [shown, setShown] = useState<Shown>({
    key: stageKey,
    order,
    from: null,
    isAfter: false,
  });
  const [leaving, setLeaving] = useState<readonly Leaving[]>([]);
  const lastNode = useRef<ReactNode>(children);

  if (shown.key !== stageKey) {
    const toward = directionOf(shown.order, order);
    const isMoving = mayMove();
    if (isMoving) {
      const node = lastNode.current;
      const key = shown.key;
      setLeaving((list) => [
        ...list.filter((one) => one.key !== key && one.key !== stageKey),
        { key, node, toward },
      ]);
    } else {
      setLeaving((list) => (list.length === 0 ? list : []));
    }
    setShown({ key: stageKey, order, from: toward === 0 ? 0 : -toward, isAfter: isMoving });
  } else if (shown.order !== order) {
    setShown({ ...shown, order });
  }

  useLayoutEffect(() => {
    lastNode.current = children;
  });

  // Each goes once its quick exit has played; a timer, so a hidden window still lets it go.
  const goingKeys = leaving.map((one) => one.key).join('\n');
  useEffect(() => {
    if (goingKeys === '') return;
    const going = new Set(goingKeys.split('\n'));
    const timer = window.setTimeout(
      () => setLeaving((list) => list.filter((one) => !going.has(one.key))),
      motionDuration('short') + 40,
    );
    return () => window.clearTimeout(timer);
  }, [goingKeys]);

  return (
    <>
      {[
        ...leaving.map((one) => (
          <div
            key={one.key}
            className={styles.stage}
            data-leaving
            inert
            aria-hidden="true"
            style={{ '--_to-y': `${one.toward * SHIFT_PX}px` } as CSSProperties}
          >
            {one.node}
          </div>
        )),
        <div
          key={shown.key}
          className={styles.stage}
          data-entering={shown.from === null ? undefined : shown.isAfter ? 'after' : 'in'}
          style={
            shown.from === null
              ? undefined
              : ({ '--_from-y': `${shown.from * SHIFT_PX}px` } as CSSProperties)
          }
        >
          {children}
        </div>,
      ]}
    </>
  );
}
