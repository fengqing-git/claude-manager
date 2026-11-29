import type { Box, Point } from '../layout/geometry';
import type { Pose } from '../layout/scene';

/** The view's key in the motion field: x and y are its offset, scale its zoom. */
export const CAMERA = '__camera';

export const MIN_ZOOM = 0.2;
export const MAX_ZOOM = 2.5;
/** The whole map always fits, never magnified past life size. */
const FIT_MAX = 1;
/** An opened goal may come a little closer, and stays readable: a long column shows its top. */
const GOAL_FIT_MAX = 1.15;
const GOAL_FIT_MIN = 0.6;

export interface Viewport {
  width: number;
  height: number;
}

export interface Insets {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

export const clampZoom = (zoom: number) => Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, zoom));

export function cameraPose(x: number, y: number, scale: number): Pose {
  return { x, y, scale, opacity: 1, morph: 0, edge: 0, label: 0 };
}

/**
 * The view that shows `box` centred within the insets, which keep it clear of the controls
 * over the map's corners. The whole map always fits; an opened goal (`isGoal`) stays readable,
 * and a column too tall for that shows from its top, where what is running is.
 */
export function fitView(box: Box, viewport: Viewport, insets: Insets, isGoal = false): Pose {
  const width = Math.max(1, viewport.width - insets.left - insets.right);
  const height = Math.max(1, viewport.height - insets.top - insets.bottom);
  const boxWidth = Math.max(1, box.right - box.left);
  const boxHeight = Math.max(1, box.bottom - box.top);
  const fits = Math.min(width / boxWidth, height / boxHeight);
  const scale = isGoal
    ? Math.min(GOAL_FIT_MAX, Math.max(GOAL_FIT_MIN, fits))
    : Math.min(FIT_MAX, Math.max(MIN_ZOOM, fits));
  const x = insets.left + width / 2 - ((box.left + box.right) / 2) * scale;
  const isTooTall = isGoal && boxHeight * scale > height;
  const y = isTooTall
    ? insets.top - box.top * scale
    : insets.top + height / 2 - ((box.top + box.bottom) / 2) * scale;
  return cameraPose(x, y, scale);
}

/** The view zoomed by `factor` about a point on the screen, which stays where it is. */
export function zoomAbout(view: Pose, factor: number, at: Point): Pose {
  const scale = clampZoom(view.scale * factor);
  const ratio = scale / view.scale;
  return cameraPose(at.x - (at.x - view.x) * ratio, at.y - (at.y - view.y) * ratio, scale);
}

export function toScreen(view: Pose, point: Point): Point {
  return { x: point.x * view.scale + view.x, y: point.y * view.scale + view.y };
}
