import type { MapGoal } from '../mapModel';
import { type Box, centreOf, inflate, overlaps, polar, shift, unionAll } from './geometry';
import { type GoalShape, goalShape, type LabelSide, moreKey, type SlotMemory } from './goalShape';

export const CENTRE_RADIUS = 32;
/** The main account's face with its name and the line under it. */
export const CENTRE_BOX: Box = { left: -118, top: -38, right: 118, bottom: 88 };

const GAP = 22;
const CENTRE_GAP = 28;
const MIN_ORBIT = 150;
const RELAX_PASSES = 120;

export interface GoalPlacement {
  key: string;
  x: number;
  y: number;
  shape: GoalShape;
  /** The line from the centre reaches it without crossing another goal, so it is drawn. */
  isLinked: boolean;
}

export interface TaskPlacement {
  id: string;
  goal: string;
  x: number;
  y: number;
  radius: number;
  label: LabelSide | null;
  /** Not drawn on the map (ended, or counted in `+N`): it waits where it would come from. */
  hidden: boolean;
}

/** A goal's `+N`: the waiting tasks it does not draw one by one. */
export interface CounterPlacement {
  goal: string;
  x: number;
  y: number;
  count: number;
}

export interface Overview {
  goals: GoalPlacement[];
  tasks: Map<string, TaskPlacement>;
  counters: CounterPlacement[];
  box: Box;
  /** Every task's slot, to hand back next time. */
  slots: Map<string, string>;
}

const evenAngles = (count: number, start: number) =>
  Array.from({ length: count }, (_, index) => start + (index * 360) / count);

function firstAngle(count: number): number {
  return count === 1 ? 0 : -90 + 180 / count;
}

const boxAt = (placement: GoalPlacement) => shift(placement.shape.box, placement.x, placement.y);

/** Pushes apart whatever still overlaps, the centre staying put; the same input, the same result. */
function relax(placements: GoalPlacement[]): void {
  for (let pass = 0; pass < RELAX_PASSES; pass += 1) {
    let moved = false;
    for (let index = 0; index < placements.length; index += 1) {
      const goal = placements[index] as GoalPlacement;
      for (let other = -1; other < index; other += 1) {
        const fixed = other === -1;
        const a = fixed ? CENTRE_BOX : boxAt(placements[other] as GoalPlacement);
        const b = boxAt(goal);
        const gap = fixed ? CENTRE_GAP : GAP;
        const grown = inflate(a, gap);
        if (!overlaps(grown, b)) continue;
        const overlapX = Math.min(grown.right - b.left, b.right - grown.left);
        const overlapY = Math.min(grown.bottom - b.top, b.bottom - grown.top);
        const from = centreOf(a);
        const to = centreOf(b);
        const alongX = overlapX < overlapY;
        const sign = alongX ? (to.x >= from.x ? 1 : -1) : to.y >= from.y ? 1 : -1;
        const amount = (alongX ? overlapX : overlapY) + 0.5;
        const share = fixed ? amount : amount / 2;
        if (alongX) goal.x += sign * share;
        else goal.y += sign * share;
        if (!fixed) {
          const pushed = placements[other] as GoalPlacement;
          if (alongX) pushed.x -= sign * share;
          else pushed.y -= sign * share;
        }
        moved = true;
      }
    }
    if (!moved) return;
  }
}

/** Long strides first, then short ones to settle against what is in the way. */
const COMPACT_STRIDES = [24, 6];
const COMPACT_PASSES = 8;
const COMPACT_STEPS_PER_PASS = 240;
/** Drawing in weighs height this much more than the window's own shape does. */
const PULL_PER_ASPECT = 0.8;
/** Turns tried, in degrees, when the way straight in is blocked: a goal slides past others. */
const DETOURS = [0, 25, -25, 50, -50];
/** The window shapes the layout follows, width over height. */
export const DEFAULT_ASPECT = 1.6;
const MIN_ASPECT = 1;
const MAX_ASPECT = 2.4;

export const clampAspect = (aspect: number) =>
  Number.isFinite(aspect) ? Math.min(MAX_ASPECT, Math.max(MIN_ASPECT, aspect)) : DEFAULT_ASPECT;

/**
 * Draws each goal in toward the centre, sliding around whatever is in the way, until it would
 * touch the centre or another goal: a big goal leaves no empty quarter beside the small ones,
 * and the map takes the window's shape (`pull` weighs height against width).
 */
function compact(placements: GoalPlacement[], pull: number): void {
  const centre = inflate(CENTRE_BOX, CENTRE_GAP);
  const reachOf = (x: number, y: number) => x * x + pull * pull * y * y;
  for (let pass = 0; pass < COMPACT_PASSES; pass += 1) {
    let moved = false;
    for (const goal of placements) {
      const others = placements
        .filter((other) => other !== goal)
        .map((other) => inflate(boxAt(other), GAP));
      const isClear = (x: number, y: number) => {
        const box = shift(goal.shape.box, x, y);
        return !overlaps(centre, box) && others.every((other) => !overlaps(other, box));
      };
      for (let step = 0; step < COMPACT_STEPS_PER_PASS; step += 1) {
        const inward = Math.atan2(-pull * pull * goal.y, -goal.x);
        const reach = reachOf(goal.x, goal.y);
        let next: { x: number; y: number } | null = null;
        for (const stride of COMPACT_STRIDES) {
          for (const turn of DETOURS) {
            const angle = inward + (turn * Math.PI) / 180;
            const x = goal.x + Math.cos(angle) * stride;
            const y = goal.y + Math.sin(angle) * stride;
            if (reachOf(x, y) < reach - 1 && isClear(x, y)) {
              next = { x, y };
              break;
            }
          }
          if (next) break;
        }
        if (!next) break;
        goal.x = next.x;
        goal.y = next.y;
        moved = true;
      }
    }
    if (!moved) return;
  }
}

/** Every goal clear of the centre and of each other, with room between. */
function isSpread(placements: readonly GoalPlacement[]): boolean {
  const centre = inflate(CENTRE_BOX, CENTRE_GAP);
  const boxes = placements.map(boxAt);
  return boxes.every(
    (box, index) =>
      !overlaps(centre, box) &&
      boxes.slice(index + 1).every((other) => !overlaps(inflate(box, GAP), other)),
  );
}

/** Whether the straight line from the centre to a goal passes no other goal. */
function isClearLine(goal: GoalPlacement, placements: readonly GoalPlacement[]): boolean {
  const others = placements
    .filter((other) => other !== goal)
    .map((other) => inflate(boxAt(other), -6));
  const length = Math.hypot(goal.x, goal.y);
  for (let along = 0; along < length; along += 8) {
    const x = (goal.x * along) / length;
    const y = (goal.y * along) / length;
    const isInside = (box: Box) => x > box.left && x < box.right && y > box.top && y < box.bottom;
    if (others.some(isInside)) return false;
  }
  return true;
}

/**
 * The goals evenly round an ellipse as wide as the window's shape, in the order they first
 * appeared, just far enough out that none touches another.
 */
function startOnEllipse(
  goals: readonly MapGoal[],
  shapes: readonly GoalShape[],
  aspect: number,
): GoalPlacement[] {
  const angles = evenAngles(goals.length, firstAngle(goals.length));
  const at = (scale: number) =>
    goals.map((goal, index) => {
      const point = polar(scale, angles[index] ?? 0);
      return {
        key: goal.key,
        x: point.x * aspect,
        y: point.y,
        shape: shapes[index] as GoalShape,
        isLinked: true,
      };
    });
  let scale = MIN_ORBIT;
  for (let tries = 0; tries < 400 && !isSpread(at(scale)); tries += 1) scale *= 1.06;
  return at(scale);
}

/** Past this many goals, a ring jams: they start on a spiral that fills the middle instead. */
const RING_GOALS = 10;
const GOLDEN_ANGLE = 137.508;

/**
 * Many goals start on a sunflower spiral in the order they first appeared, the first nearest the
 * centre, spaced by their average size and stretched to the window's shape.
 */
function startOnSpiral(
  goals: readonly MapGoal[],
  shapes: readonly GoalShape[],
  aspect: number,
): GoalPlacement[] {
  const area =
    shapes.reduce(
      (sum, shape) =>
        sum + (shape.box.right - shape.box.left + GAP) * (shape.box.bottom - shape.box.top + GAP),
      0,
    ) / Math.max(1, shapes.length);
  const spacing = Math.sqrt(area / Math.PI) / Math.sqrt(aspect);
  const inner = Math.hypot(CENTRE_BOX.right, CENTRE_BOX.bottom);
  return goals.map((goal, index) => {
    const point = polar(inner + spacing * Math.sqrt(index + 1) * 1.6, index * GOLDEN_ANGLE - 90);
    return {
      key: goal.key,
      x: point.x * aspect,
      y: point.y,
      shape: shapes[index] as GoalShape,
      isLinked: true,
    };
  });
}

/**
 * The constellation: the main account at the centre, each goal around it in the order it first
 * appeared (started round an ellipse, or a spiral when there are many, then drawn in as far as
 * it goes), each goal's tasks on its own orbit.
 */
export function overviewLayout(
  goals: readonly MapGoal[],
  previous?: SlotMemory,
  /** The window's width over its height: the map takes the same shape. */
  aspect = DEFAULT_ASPECT,
): Overview {
  const shape = clampAspect(aspect);
  const shapes = goals.map((goal) => goalShape(goal, previous));
  const placements =
    goals.length > RING_GOALS
      ? startOnSpiral(goals, shapes, shape)
      : startOnEllipse(goals, shapes, shape);
  relax(placements);
  compact(placements, shape * PULL_PER_ASPECT);
  for (const placement of placements) placement.isLinked = isClearLine(placement, placements);

  const tasks = new Map<string, TaskPlacement>();
  const counters: CounterPlacement[] = [];
  const slots = new Map<string, string>();
  for (const placement of placements) {
    for (const spot of placement.shape.spots) {
      tasks.set(spot.id, {
        id: spot.id,
        goal: placement.key,
        x: placement.x + spot.x,
        y: placement.y + spot.y,
        radius: spot.radius,
        label: spot.label,
        hidden: spot.hidden,
      });
      if (spot.slot) slots.set(spot.id, spot.slot);
    }
    const more = placement.shape.more;
    if (more) {
      counters.push({
        goal: placement.key,
        x: placement.x + more.x,
        y: placement.y + more.y,
        count: more.count,
      });
      slots.set(moreKey(placement.key), more.slot);
    }
  }
  const box = unionAll([CENTRE_BOX, ...placements.map(boxAt)]);
  return { goals: placements, tasks, counters, box, slots };
}
