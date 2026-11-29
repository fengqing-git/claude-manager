import type { MapFamily, MapGoal } from '../mapModel';
import { type Box, boxAround, hashOf, polar, textWidth, union, unionAll } from './geometry';

export type LabelSide = 'left' | 'right';

/** A task's place around its goal, relative to the goal's centre. */
export interface TaskSpot {
  id: string;
  x: number;
  y: number;
  radius: number;
  /** Which way its title reaches, for the tasks shown with one. */
  label: LabelSide | null;
  /**
   * Not drawn on the map: an ended task (the progress ring tells of it) or a waiting one past
   * the few shown (the counter tells of it). It waits where it would come from.
   */
  hidden: boolean;
  slot: string | null;
}

/** The counter that stands for the waiting tasks not drawn: `+N`. */
export interface MoreSpot {
  x: number;
  y: number;
  count: number;
  slot: string;
}

/** One goal drawn on its own: the planet, its moons, its name. */
export interface GoalShape {
  radius: number;
  /** The orbit its unfinished tasks ride, drawn faintly. */
  orbit: number;
  spots: TaskSpot[];
  more: MoreSpot | null;
  /** Where the title under it starts. */
  titleTop: number;
  /** Everything it draws, relative to its centre. */
  box: Box;
}

/** The slot each task had last time, so nothing trades places as tasks come and go. */
export type SlotMemory = ReadonlyMap<string, string>;

/** Two lines of title, then the line of what runs. */
export const TITLE_WIDTH = 170;
export const TITLE_HEIGHT = 54;
export const LABEL_TEXT_MAX = 120;
export const LABEL_HEIGHT = 18;
/** A running task's face and the gap after it, before its title. */
const LABEL_FACE = 19;
/** From the edge of a running task's ring to its label. */
const LABEL_GAP = 5;
/** The thin ring around a running task, outside its dot. */
export const RUNNING_RING = 3;
/** Waiting tasks drawn one by one; the rest are counted. */
export const WAITING_SHOWN = 4;

const DOT: Record<MapFamily, number> = {
  running: 4.5,
  needsYou: 4.5,
  failed: 4.5,
  review: 4,
  changes: 4,
  paused: 3.5,
  queued: 3.5,
  done: 3,
  cancelled: 3,
};

export const dotRadius = (family: MapFamily): number => DOT[family];

const isWaiting = (family: MapFamily) => family === 'queued' || family === 'paused';

/** Running tasks sit on either side, where their titles reach out without crossing. */
const LABEL_ANGLES = [0, 180, -25, 205, 25, 155];

/** The rest keep to the arcs above and below: half their span, in degrees. */
const HALF_ARC = 42;
/** Spacing along an orbit, measured at a fixed radius so a slot's angle never changes. */
const SPACING = 14;
const REFERENCE = 45;
const RING_STEP = 15;
const ORBIT_FROM_PLANET = 17;
const MAX_RINGS = 64;

export function planetRadius(tasks: number): number {
  return Math.min(36, Math.max(22, Math.round(18 + 2.4 * Math.sqrt(tasks))));
}

const angleCache = new Map<number, number[]>();

/** The slots of one orbit's arcs, centre first and alternating above and below. */
function anglesOf(ring: number): number[] {
  const known = angleCache.get(ring);
  if (known) return known;
  const step = (SPACING / (REFERENCE + RING_STEP * ring)) * (180 / Math.PI);
  const perSide = Math.max(1, Math.floor((HALF_ARC + step / 2) / step));
  const angles: number[] = [];
  for (let index = 0; index < perSide; index += 1) {
    for (const sign of [-1, 1]) {
      const offset = sign * (index + 0.5) * step;
      angles.push(-90 + offset, 90 - offset);
    }
  }
  angleCache.set(ring, angles);
  return angles;
}

interface Band {
  name: 'label' | 'active';
  capacity: (ring: number) => number;
}

const LABEL_BAND: Band = {
  name: 'label',
  capacity: (ring) => (ring === 0 ? LABEL_ANGLES.length : 0),
};
const ACTIVE_BAND: Band = { name: 'active', capacity: (ring) => anglesOf(ring).length };

function parseSlot(slot: string): { band: string; ring: number; index: number } | null {
  const [band = '', ring = '', index = ''] = slot.split(':');
  const parsed = { band, ring: Number(ring), index: Number(index) };
  return Number.isInteger(parsed.ring) && Number.isInteger(parsed.index) ? parsed : null;
}

/**
 * Gives each id a slot in its band: the one it had if still free, else the one the id prefers
 * or the next free one, innermost orbit first. Returns the ids that found no room.
 */
function claim(
  band: Band,
  ids: readonly string[],
  previous: SlotMemory | undefined,
  taken: Map<string, string>,
): string[] {
  const used = new Set<string>();
  const perRing = new Map<number, number>();
  const take = (id: string, ring: number, index: number) => {
    const slot = `${band.name}:${ring}:${index}`;
    used.add(slot);
    perRing.set(ring, (perRing.get(ring) ?? 0) + 1);
    taken.set(id, slot);
  };
  const newcomers: string[] = [];
  for (const id of ids) {
    const known = previous?.get(id);
    const parsed = known ? parseSlot(known) : null;
    if (
      known &&
      parsed &&
      parsed.band === band.name &&
      parsed.index >= 0 &&
      parsed.index < band.capacity(parsed.ring) &&
      !used.has(known)
    ) {
      take(id, parsed.ring, parsed.index);
    } else newcomers.push(id);
  }
  const left: string[] = [];
  for (const id of newcomers) {
    let placed = false;
    for (let ring = 0; ring < MAX_RINGS && !placed; ring += 1) {
      const capacity = band.capacity(ring);
      if (capacity === 0) break;
      if ((perRing.get(ring) ?? 0) >= capacity) continue;
      const preferred = hashOf(id) % capacity;
      for (let probe = 0; probe < capacity; probe += 1) {
        const index = (preferred + probe) % capacity;
        if (!used.has(`${band.name}:${ring}:${index}`)) {
          take(id, ring, index);
          placed = true;
          break;
        }
      }
    }
    if (!placed) left.push(id);
  }
  return left;
}

/** The key the counter of a goal's waiting tasks keeps its slot under. */
export const moreKey = (goal: string) => `more:${goal}`;

/**
 * What the overview draws of a goal and where: running tasks on the sides, what waits on
 * someone above and below, the first few waiting tasks and a counter for the rest; ended tasks
 * not at all. Each keeps the slot it had.
 */
export function assignSlots(goal: MapGoal, previous?: SlotMemory): Map<string, string> {
  const taken = new Map<string, string>();
  const running = goal.tasks.filter((task) => task.family === 'running').map((task) => task.id);
  const overflow = new Set(claim(LABEL_BAND, running, previous, taken));
  const waiting = goal.tasks.filter((task) => isWaiting(task.family));
  const active = goal.tasks
    .filter(
      (task) =>
        overflow.has(task.id) ||
        (!task.isEnded && task.family !== 'running' && !isWaiting(task.family)),
    )
    .map((task) => task.id);
  const shownWaiting = waiting.slice(0, WAITING_SHOWN).map((task) => task.id);
  const counter = waiting.length > WAITING_SHOWN ? [moreKey(goal.key)] : [];
  claim(ACTIVE_BAND, [...active, ...shownWaiting, ...counter], previous, taken);
  return taken;
}

/** Where a running task's title sits, relative to the goal. */
export function labelBox(
  spot: Pick<TaskSpot, 'x' | 'y' | 'radius'>,
  side: LabelSide,
  title: string,
) {
  const width = LABEL_FACE + Math.min(textWidth(title, 12), LABEL_TEXT_MAX);
  const reach = spot.radius + RUNNING_RING + LABEL_GAP;
  const left = side === 'right' ? spot.x + reach : spot.x - reach - width;
  return {
    left,
    top: spot.y - LABEL_HEIGHT / 2,
    right: left + width,
    bottom: spot.y + LABEL_HEIGHT / 2,
  };
}

function placeOf(slot: string, orbit: number): { x: number; y: number; side: LabelSide | null } {
  const parsed = parseSlot(slot) ?? { band: 'active', ring: 0, index: 0 };
  if (parsed.band === 'label') {
    const at = polar(orbit, LABEL_ANGLES[parsed.index] ?? 0);
    return { ...at, side: at.x >= 0 ? 'right' : 'left' };
  }
  const angle = anglesOf(parsed.ring)[parsed.index] ?? -90;
  return { ...polar(orbit + RING_STEP * parsed.ring, angle), side: null };
}

export function goalShape(goal: MapGoal, previous?: SlotMemory): GoalShape {
  const radius = planetRadius(goal.tasks.length);
  const orbit = radius + ORBIT_FROM_PLANET;
  const slots = assignSlots(goal, previous);
  const counterSlot = slots.get(moreKey(goal.key));
  const waiting = goal.tasks.filter((task) => isWaiting(task.family)).length;
  const counterAt = counterSlot ? placeOf(counterSlot, orbit) : null;
  const more =
    counterSlot && counterAt
      ? { x: counterAt.x, y: counterAt.y, count: waiting - WAITING_SHOWN, slot: counterSlot }
      : null;

  const spots: TaskSpot[] = goal.tasks.map((task) => {
    const slot = slots.get(task.id) ?? null;
    const dot = dotRadius(task.family);
    if (!slot) {
      const rest = task.isEnded || !more ? { x: 0, y: 0 } : more;
      return { id: task.id, x: rest.x, y: rest.y, radius: dot, label: null, hidden: true, slot };
    }
    const at = placeOf(slot, orbit);
    return { id: task.id, x: at.x, y: at.y, radius: dot, label: at.side, hidden: false, slot };
  });

  // The title sits under whatever hangs below the planet in its width.
  const shown = spots.filter((spot) => !spot.hidden);
  let below = radius;
  for (const spot of [...shown, ...(more ? [{ ...more, radius: 8 }] : [])]) {
    if (Math.abs(spot.x) < TITLE_WIDTH / 2 + spot.radius && spot.y > 0) {
      below = Math.max(below, spot.y + spot.radius);
    }
  }
  const titleTop = below + 9;
  const titleBox: Box = {
    left: -TITLE_WIDTH / 2,
    top: titleTop,
    right: TITLE_WIDTH / 2,
    bottom: titleTop + TITLE_HEIGHT,
  };
  const byId = new Map(goal.tasks.map((task) => [task.id, task]));
  const parts = shown.map((spot) => {
    const dot = boxAround(spot.x, spot.y, spot.radius + RUNNING_RING + 1);
    const title = byId.get(spot.id)?.job.title ?? '';
    return spot.label ? union(dot, labelBox(spot, spot.label, title)) : dot;
  });
  const counter = more ? [boxAround(more.x, more.y, 14, 9)] : [];
  const box = unionAll([boxAround(0, 0, radius + 2), titleBox, ...parts, ...counter]);
  return { radius, orbit, spots, more, titleTop, box };
}
