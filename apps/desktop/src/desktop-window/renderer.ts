import { LIMITS } from './protocol';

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

/** Whether a layer's buffer pixels land exactly on device pixels. */
export function isPixelExact(layer: Layer, ratio: number): boolean {
  return (
    Math.abs(layer.scale - ratio) < 1e-3 &&
    Number.isInteger(layer.x * ratio) &&
    Number.isInteger(layer.y * ratio)
  );
}

export function clampSide(limit: number): number {
  return Math.min(LIMITS.bufferSide, Math.max(1, limit));
}
