import type { MapGoal } from '../mapModel';
import { type Box, centreOf, inflate, overlaps, type Point, shift } from './geometry';
import { TITLE_HEIGHT, TITLE_WIDTH } from './goalShape';
import { CENTRE_BOX, type Overview } from './orbitLayout';

export const PILL_WIDTH = 288;
export const PILL_TALL = 48;
export const PILL_SHORT = 32;
const PILL_GAP = 8;
/** From the goal's edge to the pills' column. */
const BRANCH = 92;
/** From a pill's left edge to the dot inside it. */
export const PILL_DOT_INSET = 17;

export const RECEDED_SCALE = 0.55;
/** Everything but the open goal fades out entirely: nothing lingers at the edges. */
export const RECEDED_OPACITY = 0;

export interface PillPlacement {
  id: string;
  /** Top left. */
  x: number;
  y: number;
  height: number;
}

/** The pill that folds the ended tasks away, or folds them back. */
export interface FoldPlacement {
  x: number;
  y: number;
  ids: string[];
  isOpen: boolean;
}

export interface Mind {
  goal: string;
  at: Point;
  pills: Map<string, PillPlacement>;
  /** Ended tasks folded into the fold pill. */
  folded: string[];
  fold: FoldPlacement | null;
  /** The centre (`centre`) and the other goals, by key: where they move to make room. */
  receded: Map<string, Point>;
  box: Box;
}

export const CENTRE_KEY = 'centre';

/** A pill's dot: where the task's mark sits once it has become a pill. */
export function pillDot(pill: Pick<PillPlacement, 'x' | 'y' | 'height'>): Point {
  return { x: pill.x + PILL_DOT_INSET, y: pill.y + pill.height / 2 };
}

/** Moves a box along `direction` until it clears `area`. */
function pushedOut(anchor: Point, box: Box, area: Box, direction: Point): Point {
  const length = Math.hypot(direction.x, direction.y) || 1;
  const unit = { x: direction.x / length, y: direction.y / length };
  let at = anchor;
  for (let step = 0; step < 80 && overlaps(shift(box, at.x, at.y), area); step += 1) {
    at = { x: at.x + unit.x * 24, y: at.y + unit.y * 24 };
  }
  return at;
}

const scaled = (box: Box, by: number): Box => ({
  left: box.left * by,
  top: box.top * by,
  right: box.right * by,
  bottom: box.bottom * by,
});

/**
 * One goal opened as a mind map: the goal where it was, its tasks as pills in a column to its
 * right (what is running first, the ended ones folded into one pill until asked for), and the
 * rest of the map pushed back out of the way.
 */
export function mindLayout(overview: Overview, goal: MapGoal, showEnded: boolean): Mind {
  const placement = overview.goals.find((candidate) => candidate.key === goal.key);
  const at = { x: placement?.x ?? 0, y: placement?.y ?? 0 };
  const radius = placement?.shape.radius ?? 24;
  const ordered = goal.pillOrder;
  const ended = ordered.filter((task) => task.isEnded);
  const shown = showEnded ? ordered : ordered.filter((task) => !task.isEnded);
  const hasFold = ended.length > 0;
  const heights = shown.map((task) => (task.isEnded ? PILL_SHORT : PILL_TALL));
  const total =
    heights.reduce((sum, height) => sum + height + PILL_GAP, 0) +
    (hasFold ? PILL_SHORT + PILL_GAP : 0) -
    PILL_GAP;
  const left = at.x + radius + BRANCH;
  let top = at.y - Math.max(total, 0) / 2;
  const pills = new Map<string, PillPlacement>();
  shown.forEach((task, index) => {
    const height = heights[index] ?? PILL_TALL;
    pills.set(task.id, { id: task.id, x: left, y: top, height });
    top += height + PILL_GAP;
  });
  const fold: FoldPlacement | null = hasFold
    ? { x: left, y: top, ids: ended.map((task) => task.id), isOpen: showEnded }
    : null;
  const columnBottom = hasFold ? top + PILL_SHORT : top - PILL_GAP;
  // The goal with its title, and the column: the group the view centres.
  const titleBottom = at.y + (placement?.shape.titleTop ?? radius + 9) + TITLE_HEIGHT;
  const box: Box = {
    left: at.x - Math.max(radius + 8, TITLE_WIDTH / 2),
    top: Math.min(at.y - radius - 8, at.y - total / 2),
    right: left + PILL_WIDTH,
    bottom: Math.max(titleBottom, columnBottom),
  };

  const clear = inflate(box, 56);
  const middle = centreOf(box);
  const receded = new Map<string, Point>();
  const away = (anchor: Point, own: Box) =>
    pushedOut(anchor, scaled(own, RECEDED_SCALE), clear, {
      x: anchor.x - middle.x || 1,
      y: anchor.y - middle.y,
    });
  receded.set(CENTRE_KEY, away({ x: 0, y: 0 }, CENTRE_BOX));
  for (const other of overview.goals) {
    if (other.key === goal.key) continue;
    receded.set(other.key, away({ x: other.x, y: other.y }, other.shape.box));
  }
  return {
    goal: goal.key,
    at,
    pills,
    folded: showEnded ? [] : ended.map((task) => task.id),
    fold,
    receded,
    box,
  };
}
