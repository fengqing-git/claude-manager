import { lerp, type Point } from '../layout/geometry';
import { RUNNING_RING } from '../layout/goalShape';
import { PILL_DOT_INSET, PILL_WIDTH } from '../layout/mindLayout';
import { CENTRE_BOX } from '../layout/orbitLayout';
import type { Pose } from '../layout/scene';

/** Hundredths are as fine as any screen draws. */
const fine = (value: number) => Math.round(value * 100) / 100;

const HIDDEN = 0.01;

/** Fades an element; a hidden one takes no pointer either, whatever its children ask for. */
function show(element: HTMLElement | SVGElement, opacity: number): void {
  const isHidden = opacity < HIDDEN;
  element.style.opacity = String(fine(opacity));
  element.style.visibility = isHidden ? 'hidden' : '';
  element.style.pointerEvents = isHidden ? 'none' : '';
}

/** An SVG mark at its pose: placed, scaled about its centre, faded. */
export function paintMark(element: SVGGElement, pose: Pose): void {
  element.setAttribute(
    'transform',
    `translate(${fine(pose.x)} ${fine(pose.y)}) scale(${fine(pose.scale)})`,
  );
  show(element, pose.opacity);
}

/** A task's dot, which gives way to its pill as the goal opens. */
export function paintTaskMark(element: SVGGElement, pose: Pose): void {
  element.setAttribute(
    'transform',
    `translate(${fine(pose.x)} ${fine(pose.y)}) scale(${fine(pose.scale)})`,
  );
  show(element, pose.opacity * (1 - pose.morph));
}

/** HTML laid over the marks: placed and scaled the same way. */
export function paintAnchor(element: HTMLElement, pose: Pose): void {
  element.style.transform = `translate(${fine(pose.x)}px, ${fine(pose.y)}px) scale(${fine(pose.scale)})`;
  show(element, pose.opacity);
}

/** A label that shows with its node, while its `label` channel is up. */
export function paintLabel(element: HTMLElement, pose: Pose): void {
  element.style.transform = `translate(${fine(pose.x)}px, ${fine(pose.y)}px) scale(${fine(pose.scale)})`;
  show(element, pose.opacity * pose.label * (1 - pose.morph));
}

/** What sits inside an anchor and shows only while its node's `label` channel is up. */
export function paintFade(element: HTMLElement | SVGElement, pose: Pose): void {
  show(element, pose.label);
}

/** A task's pill, grown out of its dot; its height is in `data-height`, read without layout. */
export function paintPill(element: HTMLElement, pose: Pose): void {
  const height = Number(element.dataset.height) || 0;
  const grow = 0.94 + 0.06 * pose.morph;
  element.style.transform = `translate(${fine(pose.x - PILL_DOT_INSET)}px, ${fine(pose.y - height / 2)}px) scale(${fine(grow)})`;
  show(element, pose.opacity * pose.morph);
}

/** The view: the same offset and zoom for the marks and the HTML over them. */
export function paintCamera(svg: SVGGElement | null, html: HTMLElement | null, pose: Pose): void {
  svg?.setAttribute(
    'transform',
    `translate(${fine(pose.x)} ${fine(pose.y)}) scale(${Math.round(pose.scale * 10_000) / 10_000})`,
  );
  if (html) {
    html.style.transform = `translate(${fine(pose.x)}px, ${fine(pose.y)}px) scale(${Math.round(pose.scale * 10_000) / 10_000})`;
  }
}

const point = (at: Point) => `${fine(at.x)} ${fine(at.y)}`;

function unit(from: Point, to: Point): Point {
  const length = Math.hypot(to.x - from.x, to.y - from.y) || 1;
  return { x: (to.x - from.x) / length, y: (to.y - from.y) / length };
}

/** Where the centre's name and its line sit under its face, relative to the centre. */
const CENTRE_TEXT = { top: 40, bottom: CENTRE_BOX.bottom, half: CENTRE_BOX.right };

/** How far from the centre a line leaving it must start: past its face, and past its words. */
function centreReach(direction: Point, radius: number): number {
  if (direction.y <= 0) return radius;
  const side = Math.abs(direction.x) < 1e-6 ? Infinity : CENTRE_TEXT.half / Math.abs(direction.x);
  // A line that leaves through the side above the words never crosses them.
  if (side * direction.y < CENTRE_TEXT.top) return radius;
  return Math.max(radius, Math.min(CENTRE_TEXT.bottom / direction.y, side) + 6);
}

/** The line from the centre to a goal, between their edges. */
export function linkPath(centre: Pose, centreRadius: number, goal: Pose, goalRadius: number) {
  const direction = unit(centre, goal);
  const reach = centreReach(direction, centreRadius) * centre.scale;
  const from = { x: centre.x + direction.x * reach, y: centre.y + direction.y * reach };
  const to = {
    x: goal.x - direction.x * goalRadius * goal.scale,
    y: goal.y - direction.y * goalRadius * goal.scale,
  };
  return `M${point(from)}L${point(to)}`;
}

/**
 * The branch from a goal to one of its tasks: a short straight spoke on the map, an S curve
 * into the pill's left edge once the goal opens, and every shape in between.
 */
export function spokePath(goal: Pose, goalRadius: number, task: Pose, taskRadius: number) {
  const direction = unit(goal, task);
  const reach = (taskRadius + RUNNING_RING) * task.scale;
  const straightFrom = {
    x: goal.x + direction.x * goalRadius * goal.scale,
    y: goal.y + direction.y * goalRadius * goal.scale,
  };
  const straightTo = { x: task.x - direction.x * reach, y: task.y - direction.y * reach };
  const curveFrom = { x: goal.x + goalRadius * goal.scale, y: goal.y };
  const curveTo = { x: task.x - PILL_DOT_INSET, y: task.y };
  const share = task.morph;
  const from = {
    x: lerp(straightFrom.x, curveFrom.x, share),
    y: lerp(straightFrom.y, curveFrom.y, share),
  };
  const to = { x: lerp(straightTo.x, curveTo.x, share), y: lerp(straightTo.y, curveTo.y, share) };
  const bend = (to.x - from.x) * 0.5;
  const first = {
    x: lerp(from.x + (to.x - from.x) / 3, from.x + bend, share),
    y: lerp(from.y + (to.y - from.y) / 3, from.y, share),
  };
  const second = {
    x: lerp(from.x + ((to.x - from.x) * 2) / 3, to.x - bend, share),
    y: lerp(from.y + ((to.y - from.y) * 2) / 3, to.y, share),
  };
  return `M${point(from)}C${point(first)} ${point(second)} ${point(to)}`;
}

/**
 * A dependency, from the task that must be accepted first to the one waiting on it: a gentle
 * arc between dots, and a loop out past the pills' right edges once both are pills.
 */
export function dependencyPath(from: Pose, fromRadius: number, to: Pose, toRadius: number) {
  const share = Math.min(from.morph, to.morph);
  const direction = unit(from, to);
  const dotFrom = { x: from.x + direction.x * fromRadius, y: from.y + direction.y * fromRadius };
  const dotTo = { x: to.x - direction.x * toRadius, y: to.y - direction.y * toRadius };
  const edge = PILL_WIDTH - PILL_DOT_INSET;
  const pillFrom = { x: from.x + edge, y: from.y };
  const pillTo = { x: to.x + edge, y: to.y };
  const start = { x: lerp(dotFrom.x, pillFrom.x, share), y: lerp(dotFrom.y, pillFrom.y, share) };
  const end = { x: lerp(dotTo.x, pillTo.x, share), y: lerp(dotTo.y, pillTo.y, share) };
  const length = Math.hypot(end.x - start.x, end.y - start.y);
  const middle = { x: (start.x + end.x) / 2, y: (start.y + end.y) / 2 };
  const arc = {
    x: middle.x - direction.y * length * 0.22,
    y: middle.y + direction.x * length * 0.22,
  };
  const loop = 18 + Math.min(40, length * 0.12);
  const first = { x: lerp(arc.x, start.x + loop, share), y: lerp(arc.y, start.y, share) };
  const second = { x: lerp(arc.x, end.x + loop, share), y: lerp(arc.y, end.y, share) };
  return `M${point(start)}C${point(first)} ${point(second)} ${point(end)}`;
}
