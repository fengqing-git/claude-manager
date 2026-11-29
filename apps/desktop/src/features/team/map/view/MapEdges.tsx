import { memo, useLayoutEffect, useRef, useState } from 'react';
import { CENTRE_RADIUS } from '../layout/orbitLayout';
import { nodeKey, type Pose } from '../layout/scene';
import type { MapDependency, MapFamily } from '../mapModel';
import type { MotionField } from '../motion/MotionField';
import marks from './Marks.module.css';
import { dependencyPath, linkPath, spokePath } from './paint';

export interface SpokeEdge {
  id: string;
  goal: string;
  family: MapFamily;
  isActive: boolean;
}

interface EdgeGeometry {
  goalRadius: ReadonlyMap<string, number>;
  taskRadius: ReadonlyMap<string, number>;
}

const fine = (value: number) => String(Math.round(value * 100) / 100);

/** Writes a line's path and opacity, only when they changed. */
function draw(element: SVGPathElement | undefined, path: string, opacity: number) {
  if (!element) return;
  if (element.getAttribute('d') !== path) element.setAttribute('d', path);
  const visible = opacity > 0.01;
  element.style.opacity = fine(opacity);
  element.style.visibility = visible ? '' : 'hidden';
}

const tone = (family: MapFamily) =>
  family === 'running' || family === 'needsYou' ? family : undefined;

/** The paths of one kind of line by key, with one ref per key that never changes. */
class PathRefs {
  private readonly elements = new Map<string, SVGPathElement>();
  private readonly refs = new Map<string, (element: SVGPathElement | null) => void>();

  get(key: string): SVGPathElement | undefined {
    return this.elements.get(key);
  }

  refFor(key: string): (element: SVGPathElement | null) => void {
    let ref = this.refs.get(key);
    if (!ref) {
      ref = (element) => {
        if (element) this.elements.set(key, element);
        else {
          this.elements.delete(key);
          this.refs.delete(key);
        }
      };
      this.refs.set(key, ref);
    }
    return ref;
  }
}

/**
 * Every line on the map, redrawn from the motion field's poses on each frame something moves:
 * the centre to each goal, each goal to its unfinished tasks, and the dependencies.
 */
export const MapEdges = memo(function MapEdges({
  field,
  goals,
  spokes,
  dependencies,
  lit,
  geometry,
}: {
  field: MotionField;
  goals: readonly string[];
  spokes: readonly SpokeEdge[];
  dependencies: readonly MapDependency[];
  /** The task whose dependencies stand out, hovered or focused. */
  lit: string | null;
  geometry: EdgeGeometry;
}) {
  const [links] = useState(() => new PathRefs());
  const [spokePaths] = useState(() => new PathRefs());
  const [dependencyPaths] = useState(() => new PathRefs());
  // Each render hands the frame loop a drawing of the lines as they now are.
  const redraw = useRef<() => void>(() => {});
  redraw.current = () => {
    const at = (key: string): Pose | undefined => field.pose(key);
    const centre = at(nodeKey.centre);
    for (const goal of goals) {
      const pose = at(nodeKey.goal(goal));
      if (!centre || !pose) continue;
      draw(
        links.get(goal),
        linkPath(centre, CENTRE_RADIUS + 8, pose, (geometry.goalRadius.get(goal) ?? 24) + 4),
        Math.min(centre.opacity, pose.opacity) * pose.edge,
      );
    }
    for (const line of spokes) {
      const goal = at(nodeKey.goal(line.goal));
      const task = at(nodeKey.task(line.id));
      if (!goal || !task) continue;
      draw(
        spokePaths.get(line.id),
        spokePath(
          goal,
          geometry.goalRadius.get(line.goal) ?? 24,
          task,
          geometry.taskRadius.get(line.id) ?? 4,
        ),
        task.edge * Math.min(goal.opacity, task.opacity),
      );
    }
    for (const arrow of dependencies) {
      const from = at(nodeKey.task(arrow.from));
      const to = at(nodeKey.task(arrow.to));
      if (!from || !to) continue;
      draw(
        dependencyPaths.get(arrow.key),
        dependencyPath(
          from,
          (geometry.taskRadius.get(arrow.from) ?? 4) + 3,
          to,
          (geometry.taskRadius.get(arrow.to) ?? 4) + 3,
        ),
        Math.min(from.opacity, to.opacity),
      );
    }
  };
  // Lines live in the map's own space: a frame where only the view moves leaves them as they are.
  useLayoutEffect(
    () => field.onFrame((change) => (change.nodes ? redraw.current() : undefined)),
    [field],
  );
  // Lines just added are drawn before the browser paints them.
  useLayoutEffect(() => redraw.current());

  return (
    <g>
      <g>
        {goals.map((goal) => (
          <path key={goal} ref={links.refFor(goal)} className={marks.link} />
        ))}
      </g>
      <g>
        {spokes
          .filter((line) => !line.isActive)
          .map((line) => (
            <path
              key={line.id}
              ref={spokePaths.refFor(line.id)}
              className={marks.spoke}
              data-tone={tone(line.family)}
            />
          ))}
      </g>
      {/* One flow for every line into running work: the dashes move in step, one repaint a step. */}
      <g className={marks.flow}>
        {spokes
          .filter((line) => line.isActive)
          .map((line) => (
            <path
              key={line.id}
              ref={spokePaths.refFor(line.id)}
              className={marks.spoke}
              data-tone={tone(line.family)}
            />
          ))}
      </g>
      <g>
        {dependencies.map((arrow) => (
          <path
            key={arrow.key}
            ref={dependencyPaths.refFor(arrow.key)}
            className={marks.dependency}
            data-lit={lit !== null && (arrow.from === lit || arrow.to === lit) ? true : undefined}
          />
        ))}
      </g>
    </g>
  );
});
