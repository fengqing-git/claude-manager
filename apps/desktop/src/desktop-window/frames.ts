import type { FrameClock, FrameTiming } from './frameClock';
import { decompressSizePrepended, Lz4Error } from './lz4';
import { FrameError, type FrameHeader, type FrameRect, parseFrame } from './protocol';
import type { Renderer } from './renderer';
import type { Surfaces } from './surfaces';

export interface FrameOptions {
  surfaces: Surfaces;
  renderer: Pick<Renderer, 'resize' | 'upload'>;
  /** Tells Linux the window may send its next frame, with what the page measured of it. */
  acknowledge(id: number, serial: number, timing?: FrameTiming): void;
  /** New pixels are in the renderer and should be drawn. */
  onPixels(): void;
  /** A rectangle that starts on the surface's first row; `pixels` is only lent. */
  onFirstRow?(frame: FrameHeader, rect: FrameRect, pixels: Uint8Array): void;
  /** Times each frame for the shell's smoothness statistics. */
  clock?: FrameClock;
}

/** Scratch space larger than this is given back once frames get small again. */
const KEEP_BYTES = 64 << 20;

/**
 * Takes frames from the shell: checks each header, decompresses every rectangle into the
 * surface's texture, then acknowledges the frame so Linux sends the next. Every frame whose id
 * and serial can be read is acknowledged, even one whose pixels are refused, so a window never
 * waits for a frame this page dropped.
 */
export class FrameReceiver {
  private scratch = new Uint8Array(0);
  private readonly warned = new Set<string>();

  constructor(private readonly options: FrameOptions) {}

  receive(buffer: ArrayBuffer): void {
    const started = this.options.clock?.start();
    const answer = (id: number, serial: number) =>
      this.options.acknowledge(
        id,
        serial,
        started === undefined ? undefined : this.options.clock?.answer(id, serial, started),
      );
    let header: FrameHeader;
    let payload: Uint8Array;
    try {
      ({ header, payload } = parseFrame(buffer));
    } catch (error) {
      if (!(error instanceof FrameError)) throw error;
      this.warn(error.message, error);
      if (error.frame) answer(error.frame.id, error.frame.serial);
      return;
    }
    if (this.draw(header, payload)) this.options.onPixels();
    answer(header.id, header.serial);
  }

  private draw(header: FrameHeader, payload: Uint8Array): boolean {
    const { surfaces, renderer } = this.options;
    const surface = surfaces.ensure(header.id);
    if (!surface) {
      this.warn('a frame for one surface too many');
      return false;
    }
    if (!renderer.resize(header.id, header.width, header.height)) {
      this.warn('a frame larger than the renderer can hold');
      return false;
    }
    let offset = 0;
    for (const rect of header.rects) {
      const block = payload.subarray(offset, offset + rect.len);
      offset += rect.len;
      const size = rect.width * rect.height * 4;
      const pixels = this.space(size);
      if (!pixels) {
        this.warn('no memory for a frame rectangle');
        continue;
      }
      try {
        decompressSizePrepended(block, size, pixels);
      } catch (error) {
        if (!(error instanceof Lz4Error)) throw error;
        this.warn('a rectangle that is not valid LZ4', error);
        continue;
      }
      renderer.upload(header.id, rect.x, rect.y, rect.width, rect.height, pixels);
      if (rect.y === 0) this.options.onFirstRow?.(header, rect, pixels);
    }
    surface.buffer = { width: header.width, height: header.height, scale: header.scale };
    return true;
  }

  /** A view of exactly `size` scratch bytes. */
  private space(size: number): Uint8Array | null {
    if (
      size > this.scratch.length ||
      (this.scratch.length > KEEP_BYTES && size <= KEEP_BYTES / 4)
    ) {
      try {
        this.scratch = new Uint8Array(size);
      } catch {
        this.scratch = new Uint8Array(0);
        return null;
      }
    }
    return this.scratch.subarray(0, size);
  }

  private warn(reason: string, error?: unknown): void {
    if (this.warned.has(reason)) return;
    this.warned.add(reason);
    console.warn(`desktop window: ${reason}`, error ?? '');
  }
}
