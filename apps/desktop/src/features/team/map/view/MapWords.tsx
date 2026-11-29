import { useTranslation } from 'react-i18next';
import type { Instance } from '@/ipc/types';
import type { Overview } from '../layout/orbitLayout';
import { nodeKey } from '../layout/scene';
import { FINISHED_GROUP, type LeaderMap, type MapGoal, type MapTask } from '../mapModel';
import type { MotionField } from '../motion/MotionField';
import { CentreCard } from './CentreNode';
import { GoalLabel } from './GoalNode';
import { MoreCounter, TaskLabel } from './TaskNode';
import { FoldPill, TaskPill } from './TaskPill';

interface MapWordsProps {
  field: MotionField;
  map: LeaderMap;
  overview: Overview;
  goals: ReadonlyMap<string, MapGoal>;
  tasks: ReadonlyMap<string, MapTask>;
  instance: Pick<Instance, 'id' | 'name' | 'color' | 'avatar'> | null;
  name: string;
  titleOf: (goal: MapGoal) => string;
  /** Goals whose pills are mounted: the open one, and one fading out. */
  pillGoals: readonly string[];
  open: string | null;
  showEnded: boolean;
  showFinished: boolean;
  focused: string | null;
}

/** The written layer over the marks: names, counts, running tasks' titles, and pills. */
export function MapWords({
  field,
  map,
  overview,
  goals,
  tasks,
  instance,
  name,
  titleOf,
  pillGoals,
  open,
  showEnded,
  showFinished,
  focused,
}: MapWordsProps) {
  const { t } = useTranslation();
  const pillGoal = pillGoals[0] ? goals.get(pillGoals[0]) : undefined;
  const endedInPillGoal = pillGoal?.tasks.filter((task) => task.isEnded).length ?? 0;
  return (
    <>
      <CentreCard
        field={field}
        instance={instance}
        name={name}
        running={map.running}
        needsYou={map.needsYou}
        done={map.done}
        total={map.total}
      />
      {overview.goals.map((placed) => {
        const goal = goals.get(placed.key);
        if (!goal) return null;
        const isGroup = goal.key === FINISHED_GROUP;
        return (
          <GoalLabel
            key={placed.key}
            field={field}
            goalKey={placed.key}
            title={titleOf(goal)}
            titleTop={placed.shape.titleTop}
            done={goal.done}
            total={goal.total}
            running={goal.counts.running}
            needsYou={goal.needsYou}
            isFinished={goal.isFinished}
            isFocused={focused === nodeKey.goal(placed.key)}
            hint={
              isGroup
                ? t(showFinished ? 'teamMap.finished.hide' : 'teamMap.finished.show')
                : undefined
            }
          />
        );
      })}
      {overview.counters.map((counter) => (
        <MoreCounter
          key={counter.goal}
          field={field}
          goalKey={counter.goal}
          count={counter.count}
        />
      ))}
      {[...overview.tasks.values()].map((placed) => {
        const task = tasks.get(placed.id);
        if (!task || !placed.label) return null;
        return (
          <TaskLabel
            key={placed.id}
            field={field}
            job={task.job}
            side={placed.label}
            radius={placed.radius}
          />
        );
      })}
      {pillGoals.flatMap((key) =>
        (goals.get(key)?.tasks ?? []).map((task) => (
          <TaskPill
            key={`pill:${task.id}`}
            field={field}
            job={task.job}
            family={task.family}
            isEnded={task.isEnded}
            isFocused={focused === nodeKey.task(task.id)}
          />
        )),
      )}
      {endedInPillGoal > 0 && (
        <FoldPill
          field={field}
          count={endedInPillGoal}
          isOpen={showEnded && open === pillGoal?.key}
          isFocused={focused === nodeKey.fold}
        />
      )}
    </>
  );
}
