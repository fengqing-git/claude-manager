// The arithmetic of the image viewer. Offsets are from the stage's center, in screen pixels.

export interface Size {
  width: number;
  height: number;
}

export interface Point {
  x: number;
  y: number;
}

export interface ImageView extends Point {
  zoom: number;
}

const MAX_ZOOM = 8;
const ZOOM_STEPS = [0.1, 0.25, 0.5, 0.75, 1, 1.5, 2, 3, 4, 6, 8];
/** Some room around an image shown whole, so it doesn't touch the toolbar. */
const FIT_MARGIN_PX = 48;

/** The largest size that shows all of the image; small ones stay at their real size. */
export function fitZoom(image: Size, stage: Size): number {
  if (image.width <= 0 || image.height <= 0) return 1;
  const width = Math.max(1, stage.width - FIT_MARGIN_PX * 2);
  const height = Math.max(1, stage.height - FIT_MARGIN_PX * 2);
  return Math.min(1, width / image.width, height / image.height);
}

export function clampZoom(zoom: number, image: Size, stage: Size): number {
  return Math.min(MAX_ZOOM, Math.max(fitZoom(image, stage), zoom));
}

/** Keeps the image over the stage: no panning along a side that fits, no edge past the middle. */
export function clampView(view: ImageView, image: Size, stage: Size): ImageView {
  const room = (length: number, available: number) =>
    Math.max(0, (length * view.zoom - available) / 2);
  const roomX = room(image.width, stage.width);
  const roomY = room(image.height, stage.height);
  // Adding zero turns a -0 from the clamp into a plain 0.
  return {
    zoom: view.zoom,
    x: Math.min(roomX, Math.max(-roomX, view.x)) + 0,
    y: Math.min(roomY, Math.max(-roomY, view.y)) + 0,
  };
}

/** A new zoom that leaves the same spot of the image under `point`. */
export function zoomAt(
  view: ImageView,
  zoom: number,
  point: Point,
  image: Size,
  stage: Size,
): ImageView {
  const next = clampZoom(zoom, image, stage);
  const ratio = next / view.zoom;
  return clampView(
    {
      zoom: next,
      x: point.x - (point.x - view.x) * ratio,
      y: point.y - (point.y - view.y) * ratio,
    },
    image,
    stage,
  );
}

/** The next round percentage up or down, so the buttons land on figures worth reading. */
export function stepZoom(zoom: number, direction: 1 | -1): number {
  const slack = 0.001;
  if (direction > 0) return ZOOM_STEPS.find((step) => step > zoom + slack) ?? MAX_ZOOM;
  return [...ZOOM_STEPS].reverse().find((step) => step < zoom - slack) ?? 0;
}

/** How far a wheel or trackpad movement zooms; a pinch reports far smaller deltas. */
export function wheelZoom(zoom: number, deltaY: number, isPinch: boolean): number {
  return zoom * Math.exp(-deltaY * (isPinch ? 0.01 : 0.002));
}

export function isAtFit(zoom: number, image: Size, stage: Size): boolean {
  return Math.abs(zoom - fitZoom(image, stage)) < 0.001;
}
