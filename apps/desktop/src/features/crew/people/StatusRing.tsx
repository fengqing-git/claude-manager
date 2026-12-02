import { CircleAlert, Clock, KeyRound, MessageCircleQuestion, Pause } from 'lucide-react';
import type { ReactNode } from 'react';
import { classNames } from '@/ui/classNames';
import type { CardState } from '../lineup/model/cards';
import styles from './StatusRing.module.css';

/** More seats than this and the ring stops counting them one by one. */
const MAX_SEGMENTS = 8;
const STROKE = 2.5;
/** Between the tile and its ring. */
const GAP = 3;
/** Between two segments, in pixels along the ring. */
const CUT = 3.5;

/** A rounded square's outline, clockwise from its top middle. */
function outline(side: number, radius: number): { d: string; length: number } {
  const low = STROKE / 2;
  const high = side - STROKE / 2;
  const middle = side / 2;
  const arc = `A${radius} ${radius} 0 0 1`;
  const d = [
    `M${middle} ${low}`,
    `H${high - radius}`,
    `${arc} ${high} ${low + radius}`,
    `V${high - radius}`,
    `${arc} ${high - radius} ${high}`,
    `H${low + radius}`,
    `${arc} ${low} ${high - radius}`,
    `V${low + radius}`,
    `${arc} ${low + radius} ${low}`,
    'Z',
  ].join('');
  const straight = (high - low - 2 * radius) * 4;
  return { d, length: straight + 2 * Math.PI * radius };
}

const BADGES: Partial<Record<CardState, typeof Clock>> = {
  resting: Clock,
  held: Pause,
  unavailable: CircleAlert,
};

/**
 * The ring around a card's tile: its color says how the card stands, and while it works its
 * segments, one per seat, light up as seats are taken. Resting, held and unavailable carry a
 * small mark too, as does one that asks the person, so color is never all that tells. Decorative: the card says the same in words.
 */
export function StatusRing({
  state,
  running,
  seats,
  size,
  isAsking = false,
  isUnauthorized = false,
  children,
  className,
}: {
  state: CardState;
  running: number;
  seats: number;
  /** The tile's side; the ring stands outside it. */
  size: number;
  /** A task of it waits for the person's answer. */
  isAsking?: boolean;
  /** It only waits for the person to authorize it, which is no trouble. */
  isUnauthorized?: boolean;
  children: ReactNode;
  className?: string;
}) {
  const side = size + 2 * (GAP + STROKE);
  const { d, length } = outline(side, size * 0.3 + GAP + STROKE / 2);
  const counts = state === 'working' && seats > 1 && seats <= MAX_SEGMENTS;
  const step = length / Math.max(1, seats);
  const shown = isUnauthorized ? 'resting' : state;
  const Badge = isAsking ? MessageCircleQuestion : isUnauthorized ? KeyRound : BADGES[state];
  return (
    <span
      className={classNames(styles.ring, className)}
      data-state={shown}
      style={{ width: side, height: side }}
      aria-hidden="true"
    >
      <svg className={styles.line} viewBox={`0 0 ${side} ${side}`} fill="none" aria-hidden="true">
        {counts ? (
          Array.from({ length: seats }, (_, index) => (
            <path
              // biome-ignore lint/suspicious/noArrayIndexKey: seats are told apart by their place.
              key={index}
              d={d}
              className={styles.segment}
              data-lit={index < running || undefined}
              strokeWidth={STROKE}
              strokeDasharray={`${step - CUT} ${length - step + CUT}`}
              strokeDashoffset={-(index * step + CUT / 2)}
            />
          ))
        ) : (
          <path d={d} className={styles.segment} data-lit="" strokeWidth={STROKE} />
        )}
      </svg>
      {children}
      {Badge && (
        <span className={styles.badge} data-badge={isAsking ? 'asking' : shown}>
          <Badge strokeWidth={2.6} aria-hidden="true" />
        </span>
      )}
    </span>
  );
}
