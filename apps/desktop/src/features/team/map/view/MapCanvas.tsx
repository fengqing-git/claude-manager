import { type KeyboardEvent, useCallback, useLayoutEffect, useMemo, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import '@/features/team/orders/orderTones.css';
import type { Instance } from '@/ipc/types';
import type { SlotMemory } from '../layout/goalShape';
import { overviewLayout } from '../layout/orbitLayout';
import { nodeKey, type Pose, sceneOf } from '../layout/scene';
import {
  dependenciesIn,
  FINISHED_GROUP,
  foldFinished,
  type LeaderMap,
  layoutKeyOf,
  type MapGoal,
  type MapTask,
} from '../mapModel';
import { CAMERA } from '../motion/camera';
import type { MotionField } from '../motion/MotionField';
import { HoverCard } from './HoverCard';
import styles from './MapCanvas.module.css';
import { BackControl, MapControls } from './MapControls';
import type { SpokeEdge } from './MapEdges';
import { MapMarks } from './MapMarks';
import { MapOutline } from './MapOutline';
import { MapWords } from './MapWords';
import { useMapCamera, useViewAspect, ZOOM_STEP } from './useMapCamera';
import { useMapFocus } from './useMapFocus';
import { useMotionField } from './useMapMotion';
import { useMapPointer } from './useMapPointer';
import { useOpenGoal } from './useOpenGoal';

/** Where something seen for the first time comes from: the centre at first, then its parent. */
function originOf(
  field: MotionField,
  isFirst: boolean,
  goalOf: (task: string) => string | undefined,
) {
  return (key: string): Pose | null => {
    const hidden = { scale: 0.35, opacity: 0, morph: 0, edge: 0, label: 0 };
    if (isFirst) return { x: 0, y: 0, ...hidden };
    const parent = key.startsWith('task:')
      ? field.pose(nodeKey.goal(goalOf(key.slice(5)) ?? ''))
      : field.pose(nodeKey.centre);
    return parent ? { x: parent.x, y: parent.y, ...hidden } : null;
  };
}

interface MapCanvasProps {
  map: LeaderMap;
  instance: Pick<Instance, 'id' | 'name' | 'color' | 'avatar'> | null;
  name: string;
  titleOf: (goal: MapGoal) => string;
  onOpenJob: (job: string) => void;
  /** Whether a goal is open, for what sits over the map's corner outside it. */
  onOpenChange?: (isOpen: boolean) => void;
}

/** One main account's map: drawn, moved by springs, panned and zoomed, read as a list. */
export function MapCanvas({
  map,
  instance,
  name,
  titleOf,
  onOpenJob,
  onOpenChange,
}: MapCanvasProps) {
  const { t } = useTranslation();
  const field = useMotionField();
  const canvas = useRef<HTMLElement>(null);
  const aspect = useViewAspect(canvas);
  const openGoal = useOpenGoal(map.goals);
  const { open, showEnded, showFinished } = openGoal;
  const goals = useMemo(
    () => foldFinished(map.goals, showFinished, open),
    [map.goals, showFinished, open],
  );
  const view = useMemo(() => ({ ...map, goals }), [map, goals]);
  const groupTitle = useCallback(
    (goal: MapGoal) =>
      goal.key === FINISHED_GROUP
        ? t('teamMap.finished.title', { count: goal.folded ?? 0 })
        : titleOf(goal),
    [titleOf, t],
  );

  const structure = layoutKeyOf(goals);
  const slots = useRef<SlotMemory>(new Map());
  // biome-ignore lint/correctness/useExhaustiveDependencies: `structure` stands for the goals
  const overview = useMemo(() => {
    const laid = overviewLayout(goals, slots.current, aspect);
    slots.current = laid.slots;
    return laid;
  }, [structure, aspect]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `structure` stands for the goals
  const scene = useMemo(
    () => sceneOf(overview, view, open, showEnded, openGoal.pillGoals[0] ?? null),
    [overview, open, showEnded, openGoal.pillGoals, structure],
  );
  const tasks = useMemo(() => {
    const byId = new Map<string, MapTask>();
    for (const goal of goals) for (const task of goal.tasks) byId.set(task.id, task);
    return byId;
  }, [goals]);
  const goalsByKey = useMemo(() => new Map(goals.map((goal) => [goal.key, goal])), [goals]);

  const isFirst = useRef(true);
  useLayoutEffect(() => {
    const goalOf = (id: string) => overview.tasks.get(id)?.goal;
    field.setPoses(scene.poses, {
      keep: (key) => key === CAMERA,
      origin: originOf(field, isFirst.current, goalOf),
    });
    isFirst.current = false;
  }, [field, scene, overview]);

  const clearHover = useRef<() => void>(() => {});
  const camera = useMapCamera(field, canvas, scene.box, open ?? '', () => clearHover.current());

  // What the outline lists, and where the focus goes when its node leaves the list.
  const listed = useMemo(() => {
    const keys = new Set(goals.map((goal) => nodeKey.goal(goal.key)));
    const opened = open ? goalsByKey.get(open) : undefined;
    for (const task of opened?.pillOrder ?? []) {
      if (showEnded || !task.isEnded) keys.add(nodeKey.task(task.id));
    }
    if (opened?.pillOrder.some((task) => task.isEnded)) keys.add(nodeKey.fold);
    return keys;
  }, [goals, goalsByKey, open, showEnded]);
  const fallbackOf = (key: string) => {
    const owner = key.startsWith('task:') ? overview.tasks.get(key.slice(5))?.goal : undefined;
    const candidates = [owner, open, goals[0]?.key].filter((goal): goal is string => Boolean(goal));
    return candidates.map(nodeKey.goal).find((goal) => listed.has(goal)) ?? null;
  };
  const focus = useMapFocus(canvas, field, camera, listed, fallbackOf);

  const onOpenJobRef = useRef(onOpenJob);
  onOpenJobRef.current = onOpenJob;
  const openJob = useCallback((job: string) => onOpenJobRef.current(job), []);

  // Back hands the focus to the goal it closed, so the keyboard carries on from there.
  const refocus = useRef<string | null>(null);
  const back = useCallback(() => {
    if (open) refocus.current = nodeKey.goal(open);
    openGoal.collapse();
  }, [open, openGoal.collapse]);
  useLayoutEffect(() => {
    if (open || !refocus.current) return;
    focus.focusOutline(refocus.current);
    refocus.current = null;
  }, [open, focus.focusOutline]);

  const isOpen = open !== null;
  useLayoutEffect(() => onOpenChange?.(isOpen), [isOpen, onOpenChange]);

  const activate = (node: string | null) => {
    if (node?.startsWith('task:')) openJob(node.slice(5));
    else if (node?.startsWith('goal:')) openGoal.toggleGoal(node.slice(5));
    else if (node === nodeKey.fold) openGoal.toggleEnded();
    else if (open) openGoal.collapse();
  };
  const pointer = useMapPointer(camera, activate);
  clearHover.current = pointer.clearHover;
  const { hovered, isPanning } = pointer;

  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key === 'Escape' && open) {
      event.stopPropagation();
      openGoal.collapse();
    } else if ((event.key === '+' || event.key === '=') && !event.metaKey && !event.ctrlKey) {
      camera.zoomBy(ZOOM_STEP);
    } else if (event.key === '-' && !event.metaKey && !event.ctrlKey) {
      camera.zoomBy(1 / ZOOM_STEP);
    }
  };

  const summaryOf = useCallback(
    (goal: MapGoal) =>
      [
        t('teamMap.summary.running', { count: goal.counts.running }),
        ...(goal.needsYou > 0 ? [t('teamMap.summary.needsYou', { count: goal.needsYou })] : []),
        t('teamMap.summary.done', { done: goal.done, total: goal.total }),
      ].join(' · '),
    [t],
  );

  const spotlight = focus.focused ?? hovered;
  const litTask = spotlight?.startsWith('task:') ? spotlight.slice(5) : null;
  const cardTask = !open && litTask && !isPanning ? tasks.get(litTask) : undefined;
  // biome-ignore lint/correctness/useExhaustiveDependencies: `structure` stands for the tasks
  const spokes = useMemo<SpokeEdge[]>(
    () =>
      [...overview.tasks.values()].map((placed) => ({
        id: placed.id,
        goal: placed.goal,
        family: tasks.get(placed.id)?.family ?? 'queued',
        isActive: tasks.get(placed.id)?.isActive ?? false,
      })),
    [overview, structure],
  );
  const geometry = useMemo(
    () => ({
      goalRadius: new Map(overview.goals.map((goal) => [goal.key, goal.shape.radius])),
      taskRadius: new Map([...overview.tasks.values()].map((task) => [task.id, task.radius])),
    }),
    [overview],
  );
  const allDependencies = dependenciesIn(view);
  const dependencyKey = allDependencies.map((edge) => edge.key).join(',');
  // biome-ignore lint/correctness/useExhaustiveDependencies: `dependencyKey` stands for the edges
  const dependencies = useMemo(() => allDependencies, [dependencyKey]);
  const goalKeys = useMemo(() => overview.goals.map((goal) => goal.key), [overview]);

  return (
    <section
      ref={canvas}
      className={styles.canvas}
      aria-label={t('teamMap.region', { name })}
      // Takes the focus a press gives it, so Escape and the zoom keys work after a click.
      tabIndex={-1}
      data-panning={isPanning || undefined}
      {...pointer.handlers}
      onKeyDown={onKeyDown}
    >
      <svg className={styles.drawing} aria-hidden="true">
        <g ref={camera.svgWorld}>
          <MapMarks
            field={field}
            overview={overview}
            goals={goalsByKey}
            tasks={tasks}
            spokes={spokes}
            dependencies={dependencies}
            geometry={geometry}
            goalKeys={goalKeys}
            lit={litTask}
            focused={focus.focused}
          />
        </g>
      </svg>
      <div ref={camera.htmlWorld} className={styles.words} aria-hidden="true">
        <MapWords
          field={field}
          map={map}
          overview={overview}
          goals={goalsByKey}
          tasks={tasks}
          instance={instance}
          name={name}
          titleOf={groupTitle}
          pillGoals={openGoal.pillGoals}
          open={open}
          showEnded={showEnded}
          showFinished={showFinished}
          focused={focus.focused}
        />
      </div>
      {cardTask && (
        <HoverCard
          field={field}
          job={cardTask.job}
          family={cardTask.family}
          viewport={camera.viewport}
        />
      )}
      {open && <BackControl onBack={back} />}
      <MapControls
        onZoomIn={() => camera.zoomBy(ZOOM_STEP)}
        onZoomOut={() => camera.zoomBy(1 / ZOOM_STEP)}
        onFit={camera.fit}
      />
      <MapOutline
        goals={goals}
        titleOf={groupTitle}
        summaryOf={summaryOf}
        expanded={open}
        showEnded={showEnded}
        showFinished={showFinished}
        onToggleGoal={openGoal.toggleGoal}
        onOpenTask={openJob}
        onToggleEnded={openGoal.toggleEnded}
        onCollapse={openGoal.collapse}
        onFocusNode={focus.onFocusNode}
      />
    </section>
  );
}
