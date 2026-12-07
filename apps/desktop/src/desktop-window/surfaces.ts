import { LIMITS, type SurfaceMessage, type SurfaceRole } from './protocol';

/** The pixels a surface last showed, in buffer pixels at `scale`. */
export interface SurfaceBuffer {
  width: number;
  height: number;
  scale: number;
}

export interface Surface {
  readonly id: number;
  role: SurfaceRole;
  /** Where it sits in this window and its size, in logical pixels; null until the shell says. */
  geometry: { x: number; y: number; width: number; height: number } | null;
  /** Null until its first frame: a surface without pixels is not shown and takes no input. */
  buffer: SurfaceBuffer | null;
  readonly order: number;
}

/** What a point in the window falls on, in that surface's logical pixels. */
export interface Hit {
  id: number;
  originX: number;
  originY: number;
}

/**
 * The toplevel of this window and its popups. Frames and geometry may arrive in either order,
 * so a surface exists from whichever comes first; at most `LIMITS.surfaces` at once.
 */
export class Surfaces {
  private readonly byId = new Map<number, Surface>();
  private nextOrder = 0;

  constructor(private readonly toplevel: number) {
    this.ensure(toplevel);
  }

  get(id: number): Surface | undefined {
    return this.byId.get(id);
  }

  /** The surface for `id`, created when there is room for it. */
  ensure(id: number): Surface | null {
    const known = this.byId.get(id);
    if (known) return known;
    if (this.byId.size >= LIMITS.surfaces) return null;
    const surface: Surface = {
      id,
      role: id === this.toplevel ? 'toplevel' : 'popup',
      geometry: null,
      buffer: null,
      order: this.nextOrder++,
    };
    this.byId.set(id, surface);
    return surface;
  }

  apply(message: SurfaceMessage): Surface | null {
    const surface = this.ensure(message.id);
    if (!surface) return null;
    surface.role = message.role;
    surface.geometry = {
      x: message.role === 'toplevel' ? 0 : message.x,
      y: message.role === 'toplevel' ? 0 : message.y,
      width: message.width,
      height: message.height,
    };
    return surface;
  }

  remove(id: number): boolean {
    return this.byId.delete(id);
  }

  /** The surface's top-left corner in the window, in logical pixels. */
  origin(surface: Surface): { x: number; y: number } {
    return surface.geometry && surface.role === 'popup'
      ? { x: surface.geometry.x, y: surface.geometry.y }
      : { x: 0, y: 0 };
  }

  /** Surfaces with pixels, bottom first: toplevels, then popups in the order they appeared. */
  visible(): Surface[] {
    return [...this.byId.values()]
      .filter((surface) => surface.buffer && (surface.role === 'toplevel' || surface.geometry))
      .sort((a, b) => rank(a) - rank(b) || a.order - b.order);
  }

  /**
   * The topmost popup under a point, else the toplevel, which takes everything else.
   */
  hit(x: number, y: number): Hit {
    const shown = this.visible();
    for (let index = shown.length - 1; index >= 0; index--) {
      const surface = shown[index] as Surface;
      if (surface.role !== 'popup' || !surface.buffer || !surface.geometry) continue;
      const { x: left, y: top } = surface.geometry;
      const width = logicalSide(surface.buffer.width, surface.buffer.scale);
      const height = logicalSide(surface.buffer.height, surface.buffer.scale);
      if (x >= left && y >= top && x < left + width && y < top + height) {
        return { id: surface.id, originX: left, originY: top };
      }
    }
    const toplevel = [...this.byId.values()].find((surface) => surface.role === 'toplevel');
    return { id: toplevel?.id ?? this.toplevel, originX: 0, originY: 0 };
  }
}

function rank(surface: Surface): number {
  return surface.role === 'toplevel' ? 0 : 1;
}

/**
 * The logical pixels a buffer side of `pixels` shows. At a fractional scale Linux rounds the
 * buffer up to whole pixels (1001 logical at 1.25 is 1252, not 1251.25); the part of a pixel
 * past the surface's edge is not the surface's.
 */
export function logicalSide(pixels: number, scale: number): number {
  // Absorbs a quotient that lands a hair under a whole number.
  return Math.floor(pixels / scale + 1e-6);
}
