import { type CSSProperties, type ReactNode, useEffect, useRef, useState } from 'react';
import { motionDuration } from '@/lib/motion/tokens';
import styles from '../CrewPage.module.css';
import { mayMove } from './motion';

interface Shown {
  key: string;
  project: string;
  /** The mode's place among 對話 · 陣容, which way the next one comes from. */
  index: number;
  node: ReactNode;
}

interface Leaving extends Shown {
  dx: number;
  dy: number;
}

/** How far a mode slides in from its side, and a project rises in. */
const SLIDE_PX = 12;
const RISE_PX = 8;

/**
 * The panel a mode shows, cross-fading into the next: the one shown before stays a moment, made
 * inert, fading toward the side it came from, while the new one slides in from the side it sits
 * on (a later mode from the right). Another project rises in place. Where nothing animates (tests,
 * reduced motion), the new panel just replaces the old.
 */
export function ModeStage({
  stageKey,
  project,
  index,
  panel,
  label,
  children,
}: {
  stageKey: string;
  project: string;
  index: number;
  /** The panel's id, which the mode tabs point at. */
  panel: string;
  label: string;
  children: ReactNode;
}) {
  const last = useRef<Shown>({ key: stageKey, project, index, node: children });
  const [leaving, setLeaving] = useState<Leaving | null>(null);
  const [entry, setEntry] = useState<{ key: string; dx: number; dy: number } | null>(null);

  if ((entry?.key ?? last.current.key) !== stageKey) {
    const before = last.current;
    const direction = before.project === project ? Math.sign(index - before.index) : 0;
    const dx = direction * SLIDE_PX;
    const dy = before.project === project ? 0 : RISE_PX;
    setEntry({ key: stageKey, dx, dy });
    const overlaps = mayMove();
    setLeaving(overlaps ? { ...before, dx: -dx * 0.6, dy: -dy * 0.5 } : null);
  }

  useEffect(() => {
    last.current = { key: stageKey, project, index, node: children };
  });

  useEffect(() => {
    if (!leaving) return;
    const timer = window.setTimeout(() => setLeaving(null), motionDuration('short') + 40);
    return () => window.clearTimeout(timer);
  }, [leaving]);

  const isEntering = entry?.key === stageKey;
  return (
    <div className={styles.stage}>
      {leaving && leaving.key !== stageKey && (
        <div
          key={leaving.key}
          className={styles.body}
          data-leaving=""
          inert
          aria-hidden="true"
          style={{ '--_to-x': `${leaving.dx}px`, '--_to-y': `${leaving.dy}px` } as CSSProperties}
        >
          {leaving.node}
        </div>
      )}
      <div
        key={stageKey}
        id={panel}
        className={styles.body}
        role="tabpanel"
        aria-label={label}
        data-entering={isEntering ? '' : undefined}
        style={
          isEntering
            ? ({ '--_from-x': `${entry.dx}px`, '--_from-y': `${entry.dy}px` } as CSSProperties)
            : undefined
        }
      >
        {children}
      </div>
    </div>
  );
}
