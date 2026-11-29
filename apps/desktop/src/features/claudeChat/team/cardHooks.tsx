import { useCallback, useEffect, useRef, useState } from 'react';
import { elapsedMs, isWorking } from '@/features/team/jobState';
import type { TeamJob, TeamJobState } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { stillWhenUnseen } from '../kit/stillWhenUnseen';
import { useCardReveal } from './leaderCard';
import styles from './TeamTaskCard.module.css';

const FLASH_MS = 1400;
/** Lets a tab that was just shown lay out before the card scrolls into it. */
const REVEAL_DELAY_MS = 120;

/**
 * Brings the card into view and focus when the helper's badge asks for it. The card's ref also
 * keeps its working hairline still while nobody can see it.
 */
export function useReveal(job: string | null) {
  const element = useRef<HTMLElement>(null);
  const cardRef = useCallback((node: HTMLElement | null) => {
    element.current = node;
    const release = stillWhenUnseen(node);
    return () => {
      element.current = null;
      release?.();
    };
  }, []);
  const [isFlashing, setIsFlashing] = useState(false);
  const requested = useCardReveal((state) => (job && state.job === job ? state.serial : null));
  const timers = useRef<number[]>([]);
  useEffect(() => {
    if (requested === null) return;
    // Taken up once: a card drawn again later must not jump into view by itself.
    useCardReveal.setState({ job: null });
    timers.current.push(
      window.setTimeout(() => {
        element.current?.scrollIntoView({ block: 'center' });
        element.current?.focus({ preventScroll: true });
        setIsFlashing(true);
      }, REVEAL_DELAY_MS),
      window.setTimeout(() => setIsFlashing(false), REVEAL_DELAY_MS + FLASH_MS),
    );
  }, [requested]);
  useEffect(
    () => () => {
      for (const timer of timers.current) window.clearTimeout(timer);
    },
    [],
  );
  return { element, cardRef, isFlashing };
}

/** Speaks a state change once, not every second the card redraws. */
export function useStateAnnouncement(key: string | null, text: string): string {
  const previous = useRef(key);
  const [said, setSaid] = useState('');
  useEffect(() => {
    if (key === previous.current) return;
    previous.current = key;
    if (key !== null) setSaid(text);
  }, [key, text]);
  return said;
}

/** How long its latest run took, or has taken so far: 「34 分鐘」, moving once a minute at most. */
export function Elapsed({ job }: { job: TeamJob }) {
  const format = useFormat();
  const now = useNow(isWorking(job.state) ? 30_000 : 3_600_000);
  if (job.state === 'queued') return null;
  return (
    <span className={styles.time} aria-hidden="true">
      {format.duration(elapsedMs(job, now))}
    </span>
  );
}

/** How long a task that just ended keeps its soft green, before the card settles. */
const FRESH_MS = 2200;

/**
 * True for a moment after the task reaches `state` while the card is on screen; a card drawn
 * for a task that ended long ago stays still.
 */
export function useJustReached(current: TeamJobState | null, state: TeamJobState): boolean {
  const previous = useRef(current);
  const [isFresh, setIsFresh] = useState(false);
  useEffect(() => {
    const was = previous.current;
    previous.current = current;
    if (current !== state || was === null || was === state) return;
    setIsFresh(true);
    const timer = window.setTimeout(() => setIsFresh(false), FRESH_MS);
    return () => window.clearTimeout(timer);
  }, [current, state]);
  return isFresh;
}
