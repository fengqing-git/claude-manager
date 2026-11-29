// The geometry of the avatar crop: a square viewport the picture always covers, a zoom from
// "just covers" to four times that, and the square of the original that ends up in the avatar.

export const MIN_ZOOM = 1;
export const MAX_ZOOM = 4;

export interface CropFrame {
  /** The viewport's side in CSS pixels. */
  viewport: number;
  /** The picture's natural size. */
  width: number;
  height: number;
}

/** Where the picture sits: its top left corner relative to the viewport's, and its zoom. */
export interface CropState {
  zoom: number;
  x: number;
  y: number;
}

/** A square of the original picture, in its own pixels. */
export interface CropRect {
  sx: number;
  sy: number;
  size: number;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

/** CSS pixels per picture pixel at a zoom. */
export function scaleAt(frame: CropFrame, zoom: number): number {
  return (frame.viewport / Math.min(frame.width, frame.height)) * zoom;
}

/** The picture's size on screen at a zoom. */
export function displaySize(frame: CropFrame, zoom: number): { width: number; height: number } {
  const scale = scaleAt(frame, zoom);
  return { width: frame.width * scale, height: frame.height * scale };
}

/** Keeps the viewport covered: the picture can't be moved past its edges. */
export function clampState(frame: CropFrame, state: CropState): CropState {
  const zoom = clamp(state.zoom, MIN_ZOOM, MAX_ZOOM);
  const { width, height } = displaySize(frame, zoom);
  return {
    zoom,
    x: clamp(state.x, frame.viewport - width, 0),
    y: clamp(state.y, frame.viewport - height, 0),
  };
}

/** Just covering the viewport, centered. */
export function initialState(frame: CropFrame): CropState {
  const { width, height } = displaySize(frame, MIN_ZOOM);
  return { zoom: MIN_ZOOM, x: (frame.viewport - width) / 2, y: (frame.viewport - height) / 2 };
}

/** Zooms around a point of the viewport (its center by default), which stays where it is. */
export function zoomTo(
  frame: CropFrame,
  state: CropState,
  zoom: number,
  focus = { x: frame.viewport / 2, y: frame.viewport / 2 },
): CropState {
  const next = clamp(zoom, MIN_ZOOM, MAX_ZOOM);
  const ratio = scaleAt(frame, next) / scaleAt(frame, state.zoom);
  return clampState(frame, {
    zoom: next,
    x: focus.x - (focus.x - state.x) * ratio,
    y: focus.y - (focus.y - state.y) * ratio,
  });
}

export function moveBy(frame: CropFrame, state: CropState, dx: number, dy: number): CropState {
  return clampState(frame, { ...state, x: state.x + dx, y: state.y + dy });
}

/** The part of the original the viewport shows. */
export function cropRect(frame: CropFrame, state: CropState): CropRect {
  const scale = scaleAt(frame, state.zoom);
  return { sx: (0 - state.x) / scale, sy: (0 - state.y) / scale, size: frame.viewport / scale };
}

/** The same square, kept inside the picture against the rounding of the steps that led to it. */
export function squareWithin(frame: CropFrame, rect: CropRect): CropRect {
  const size = Math.min(rect.size, frame.width, frame.height);
  return {
    sx: clamp(rect.sx, 0, frame.width - size),
    sy: clamp(rect.sy, 0, frame.height - size),
    size,
  };
}
