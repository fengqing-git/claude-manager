import type { Overview } from '../layout/orbitLayout';
import { nodeKey } from '../layout/scene';
import { type MapDependency, type MapGoal, type MapTask, progressOf } from '../mapModel';
import type { MotionField } from '../motion/MotionField';
import { CentreMark } from './CentreNode';
import { GoalMark } from './GoalNode';
import { MapEdges, type SpokeEdge } from './MapEdges';
import { TaskMark } from './TaskNode';

interface MapMarksProps {
  field: MotionField;
  overview: Overview;
  goals: ReadonlyMap<string, MapGoal>;
  tasks: ReadonlyMap<string, MapTask>;
  spokes: readonly SpokeEdge[];
  dependencies: readonly MapDependency[];
  geometry: {
    goalRadius: ReadonlyMap<string, number>;
    taskRadius: ReadonlyMap<string, number>;
  };
  goalKeys: readonly string[];
  /** The task whose dependencies stand out. */
  lit: string | null;
  /** The node the keyboard is on, ringed. */
  focused: string | null;
}

/** The drawn layer: lines first, then planets, then the tasks' marks, the centre on top. */
export function MapMarks({
  field,
  overview,
  goals,
  tasks,
  spokes,
  dependencies,
  geometry,
  goalKeys,
  lit,
  focused,
}: MapMarksProps) {
  return (
    <>
      <MapEdges
        field={field}
        goals={goalKeys}
        spokes={spokes}
        dependencies={dependencies}
        lit={lit}
        geometry={geometry}
      />
      {overview.goals.map((placed) => {
        const goal = goals.get(placed.key);
        if (!goal) return null;
        return (
          <GoalMark
            key={placed.key}
            field={field}
            goalKey={placed.key}
            radius={placed.shape.radius}
            orbit={placed.shape.orbit}
            progress={progressOf(goal)}
            isFinished={goal.isFinished}
            isFocused={focused === nodeKey.goal(placed.key)}
          />
        );
      })}
      {[...overview.tasks.values()].map((placed) => {
        const task = tasks.get(placed.id);
        if (!task) return null;
        return (
          <TaskMark
            key={placed.id}
            field={field}
            id={placed.id}
            family={task.family}
            radius={placed.radius}
            isActive={task.isActive}
            isFocused={focused === nodeKey.task(placed.id)}
          />
        );
      })}
      <CentreMark field={field} />
    </>
  );
}
