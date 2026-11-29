import type { LeaderMap } from '../mapModel';
import type { Box } from './geometry';
import { moreKey } from './goalShape';
import {
  CENTRE_KEY,
  type Mind,
  mindLayout,
  PILL_DOT_INSET,
  PILL_SHORT,
  pillDot,
  RECEDED_OPACITY,
  RECEDED_SCALE,
} from './mindLayout';
import type { Overview } from './orbitLayout';

/**
 * Everything that moves, as numbers that ease: place, scale and opacity; how far a task has
 * become a pill (`morph`); whether the line into it shows (`edge`) and its label (`label`).
 */
export interface Pose {
  x: number;
  y: number;
  scale: number;
  opacity: number;
  morph: number;
  edge: number;
  label: number;
}

export const CHANNELS = ['x', 'y', 'scale', 'opacity', 'morph', 'edge', 'label'] as const;

export const nodeKey = {
  centre: CENTRE_KEY,
  goal: (key: string) => `goal:${key}`,
  task: (id: string) => `task:${id}`,
  /** A goal's `+N`, the same key its slot is kept under. */
  counter: moreKey,
  fold: 'fold',
} as const;

export interface Scene {
  poses: Map<string, Pose>;
  /** What the view fits. */
  box: Box;
  mind: Mind | null;
}

const pose = (patch: Partial<Pose> & Pick<Pose, 'x' | 'y'>): Pose => ({
  scale: 1,
  opacity: 1,
  morph: 0,
  edge: 1,
  label: 1,
  ...patch,
});

/** Where everything is for one state of the map: the constellation, or one goal opened. */
export function sceneOf(
  overview: Overview,
  map: LeaderMap,
  expanded: string | null,
  showEnded: boolean,
  /** The goal opened last, whose pills fade out after it closes. */
  closing: string | null = null,
): Scene {
  const poses = new Map<string, Pose>();
  const goal = expanded ? map.goals.find((candidate) => candidate.key === expanded) : undefined;
  const mind = goal ? mindLayout(overview, goal, showEnded) : null;
  const ended = new Set(
    map.goals.flatMap((each) => each.tasks.filter((task) => task.isEnded).map((task) => task.id)),
  );
  if (!mind) {
    poses.set(nodeKey.centre, pose({ x: 0, y: 0 }));
    for (const placement of overview.goals) {
      poses.set(
        nodeKey.goal(placement.key),
        pose({ x: placement.x, y: placement.y, edge: placement.isLinked ? 1 : 0 }),
      );
    }
    for (const task of overview.tasks.values()) {
      poses.set(
        nodeKey.task(task.id),
        task.hidden
          ? pose({ x: task.x, y: task.y, scale: 0.5, opacity: 0, edge: 0, label: 0 })
          : pose({
              x: task.x,
              y: task.y,
              edge: ended.has(task.id) ? 0 : 1,
              label: task.label ? 1 : 0,
            }),
      );
    }
    for (const counter of overview.counters) {
      poses.set(nodeKey.counter(counter.goal), pose({ x: counter.x, y: counter.y, edge: 0 }));
    }
    const last = overview.goals.find((placement) => placement.key === closing);
    if (last) poses.set(nodeKey.fold, pose({ x: last.x, y: last.y, opacity: 0, label: 0 }));
    return { poses, box: overview.box, mind: null };
  }

  const centre = mind.receded.get(CENTRE_KEY) ?? { x: 0, y: 0 };
  poses.set(
    nodeKey.centre,
    pose({ ...centre, scale: RECEDED_SCALE, opacity: RECEDED_OPACITY, label: 0 }),
  );
  for (const counter of overview.counters) {
    const isOpen = counter.goal === mind.goal;
    const anchor = isOpen ? counter : (mind.receded.get(counter.goal) ?? counter);
    poses.set(
      nodeKey.counter(counter.goal),
      pose({ ...anchor, scale: isOpen ? 0.6 : RECEDED_SCALE, opacity: 0, edge: 0, label: 0 }),
    );
  }
  const folded = new Set(mind.folded);
  const foldDot = mind.fold ? pillDot({ ...mind.fold, height: PILL_SHORT }) : mind.at;
  for (const placement of overview.goals) {
    const isOpen = placement.key === mind.goal;
    const anchor = isOpen ? mind.at : (mind.receded.get(placement.key) ?? placement);
    poses.set(
      nodeKey.goal(placement.key),
      isOpen
        ? pose({ ...anchor, edge: 0 })
        : pose({ ...anchor, scale: RECEDED_SCALE, opacity: RECEDED_OPACITY, label: 0 }),
    );
    for (const spot of placement.shape.spots) {
      const key = nodeKey.task(spot.id);
      if (!isOpen) {
        poses.set(
          key,
          pose({
            x: anchor.x + spot.x * RECEDED_SCALE,
            y: anchor.y + spot.y * RECEDED_SCALE,
            scale: RECEDED_SCALE,
            opacity: RECEDED_OPACITY,
            edge: ended.has(spot.id) ? 0 : 1,
            label: 0,
          }),
        );
        continue;
      }
      const pill = mind.pills.get(spot.id);
      if (pill && !folded.has(spot.id)) {
        poses.set(key, pose({ ...pillDot(pill), morph: 1, label: 0 }));
      } else {
        poses.set(key, pose({ ...foldDot, scale: 0.6, opacity: 0, morph: 1, edge: 0, label: 0 }));
      }
    }
  }
  if (mind.fold) {
    poses.set(
      nodeKey.fold,
      pose({ x: mind.fold.x + PILL_DOT_INSET, y: foldDot.y, morph: 1, label: 0 }),
    );
  }
  return { poses, box: mind.box, mind };
}
