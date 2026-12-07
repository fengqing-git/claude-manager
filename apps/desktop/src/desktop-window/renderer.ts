import { LIMITS } from './protocol';
import { logicalSide } from './surfaces';

/** A surface to draw at its window position in logical pixels; its buffer is at `scale`. */
export interface Layer {
  id: number;
  x: number;
  y: number;
  scale: number;
  /**
   * Draws only the buffer's first row, stretched to this height in logical pixels: the title
   * strip, which then always has the colour of the app's own top edge.
   */
  band?: number;
  /**
   * Fills the whole window, opaque, with the colour in the middle of the buffer's first row,
   * so transparent pixels of the toplevel (rounded corners) blend onto its own edge colour.
   */
  backdrop?: boolean;
}

export type RendererKind = 'webgl2' | 'webgl' | '2d';

/** Where surfaces keep their pixels between frames, and how they reach the screen. */
export interface Renderer {
  readonly kind: RendererKind;
  /** The widest or tallest buffer this renderer can hold. */
  readonly maxSide: number;
  /** Sizes a surface's buffer, keeping what overlaps; false when it is too large to hold. */
  resize(id: number, width: number, height: number): boolean;
  /** `pixels` is `width` × `height` packed BGRA rows, premultiplied. */
  upload(id: number, x: number, y: number, width: number, height: number, pixels: Uint8Array): void;
  remove(id: number): void;
  /** Draws the layers bottom first onto a canvas of `ratio` device pixels per logical pixel. */
  draw(layers: readonly Layer[], ratio: number): void;
}

/** Where a layer's buffer lands on the canvas, in device pixels, and what of it is drawn. */
export interface Placement {
  x: number;
  y: number;
  width: number;
  height: number;
  /** The buffer pixels drawn there, from its top-left corner. */
  source: { width: number; height: number };
  /** One buffer pixel on each device pixel, so the buffer is drawn unfiltered. */
  isPixelExact: boolean;
}

/**
 * Where to draw a layer's buffer of `size` pixels on a canvas `canvasWidth` device pixels wide
 * at `ratio` device pixels per logical pixel. A buffer drawn for this canvas's scale goes pixel
 * for pixel between the device pixels nearest its edges; any other is scaled to its logical
 * size.
 */
export function placeLayer(
  layer: Layer,
  size: { width: number; height: number },
  ratio: number,
  canvasWidth: number,
): Placement {
  const { x, y, scale, band } = layer;
  // A band stretches the first row.
  const rows = (height: number) => (band === undefined ? height : 1);
  if (!isDrawnForCanvas(scale, ratio, canvasWidth)) {
    return {
      x: x * ratio,
      y: y * ratio,
      width: (size.width / scale) * ratio,
      height: (band ?? size.height / scale) * ratio,
      source: { width: size.width, height: rows(size.height) },
      isPixelExact: false,
    };
  }
  // Linux placed the surface at its exact scale, which the canvas's measured ratio only
  // approximates. Edges rounded alike meet those of the surface beside or below (a band ends
  // where the toplevel starts) without overlap or gap, which leaves out the part of a pixel
  // past the surface's edge that Linux rounds its buffers up to.
  const left = Math.round(x * scale);
  const top = Math.round(y * scale);
  const width = Math.round((x + logicalSide(size.width, scale)) * scale) - left;
  const height = Math.round((y + (band ?? logicalSide(size.height, scale))) * scale) - top;
  return {
    x: left,
    y: top,
    width,
    height,
    source: { width, height: rows(height) },
    isPixelExact: true,
  };
}

/**
 * Whether a buffer at `scale` was drawn for a canvas `canvasWidth` device pixels wide at
 * `ratio`: sized at `scale`, the canvas would come out within a device pixel of that width, so
 * they differ only by its rounding to whole device pixels (1251 for 1001 logical at 1.25).
 */
export function isDrawnForCanvas(scale: number, ratio: number, canvasWidth: number): boolean {
  return Math.abs(scale - ratio) * canvasWidth <= ratio;
}

export function clampSide(limit: number): number {
  return Math.min(LIMITS.bufferSide, Math.max(1, limit));
}
