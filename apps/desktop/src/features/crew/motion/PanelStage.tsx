import {
  type CSSProperties,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { motionDuration } from '@/lib/motion/tokens';
import { mayMove } from './motion';
import styles from './PanelStage.module.css';

const SHIFT_PX = 22;

interface Shown {
  key: string;
  depth: number;
  /** Comes in from the right (1), the left (-1) or in place (0); null for what showed first. */
  from: number | null;
}

/**
 * The right panel, the task list or one task's conversation: a task slides in from the right over
 * where the list stood, and going back the list comes in from the left, so it reads as one step
 * deeper and back. What leaves stays a moment as it was, out of reach. Where the keyboard was in
 * what left, it goes to `focusOn` of what came.
 */
export function PanelStage({
  stageKey,
  depth,
  isShown,
  focusOn,
  children,
}: {
  stageKey: string;
  depth: number;
  /** Neither hidden nor folded away in a narrow window. */
  isShown: boolean;
  focusOn: (panel: HTMLElement) => HTMLElement | null;
  children: ReactNode;
}) {
  const [shown, setShown] = useState<Shown>({ key: stageKey, depth, from: null });
  const [leaving, setLeaving] = useState<{ key: string; node: ReactNode; toward: number } | null>(
    null,
  );
  const lastNode = useRef<ReactNode>(children);
  const stage = useRef<HTMLDivElement>(null);

  if (shown.key !== stageKey) {
    const direction = Math.sign(depth - shown.depth);
    setLeaving(
      mayMove() && isShown && direction !== 0
        ? { key: shown.key, node: lastNode.current, toward: -direction }
        : null,
    );
    setShown({ key: stageKey, depth, from: direction });
  } else if (!isShown && shown.from !== null) {
    // Folded away, it stands still as its side comes back.
    setShown({ ...shown, from: null });
  }

  useLayoutEffect(() => {
    lastNode.current = children;
  });

  const firstKey = useRef(stageKey);
  const latestFocusOn = useRef(focusOn);
  latestFocusOn.current = focusOn;
  // biome-ignore lint/correctness/useExhaustiveDependencies: only when another comes.
  useEffect(() => {
    if (firstKey.current === stageKey) return;
    firstKey.current = '';
    const panel = stage.current;
    const active = document.activeElement;
    const isLost =
      active === null || active === document.body || active.closest('[inert]') !== null;
    if (panel && isShown && isLost) latestFocusOn.current(panel)?.focus({ preventScroll: true });
  }, [stageKey]);

  useEffect(() => {
    if (!leaving) return;
    const timer = window.setTimeout(() => setLeaving(null), motionDuration('short') + 40);
    return () => window.clearTimeout(timer);
  }, [leaving]);

  return (
    <div className={styles.panel}>
      {leaving && leaving.key !== shown.key && (
        <div
          key={leaving.key}
          className={styles.stage}
          data-leaving=""
          inert
          aria-hidden="true"
          style={{ '--_to-x': `${leaving.toward * SHIFT_PX}px` } as CSSProperties}
        >
          {leaving.node}
        </div>
      )}
      <div
        key={shown.key}
        ref={stage}
        className={styles.stage}
        data-entering={shown.from === null ? undefined : ''}
        style={
          shown.from === null
            ? undefined
            : ({ '--_from-x': `${shown.from * SHIFT_PX}px` } as CSSProperties)
        }
      >
        {children}
      </div>
    </div>
  );
}
