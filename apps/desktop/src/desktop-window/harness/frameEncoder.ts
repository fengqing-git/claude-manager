import { compressSizePrepended } from './lz4Compress';

export interface RectPixels {
  x: number;
  y: number;
  width: number;
  height: number;
  /** Packed BGRA rows of the rectangle, premultiplied. */
  pixels: Uint8Array;
}

/** A frame message as the shell sends it: `[u32 LE header length][JSON header][blocks]`. */
export function encodeFrame(
  frame: { id: number; serial: number; scale: number; width: number; height: number },
  rects: RectPixels[],
): ArrayBuffer {
  const blocks = rects.map((rect) => compressSizePrepended(rect.pixels));
  const header = new TextEncoder().encode(
    JSON.stringify({
      ...frame,
      rects: rects.map(({ x, y, width, height }, index) => ({
        x,
        y,
        width,
        height,
        len: (blocks[index] as Uint8Array).length,
      })),
    }),
  );
  const total = 4 + header.length + blocks.reduce((sum, block) => sum + block.length, 0);
  const bytes = new Uint8Array(total);
  new DataView(bytes.buffer).setUint32(0, header.length, true);
  bytes.set(header, 4);
  let offset = 4 + header.length;
  for (const block of blocks) {
    bytes.set(block, offset);
    offset += block.length;
  }
  return bytes.buffer;
}

/** The packed rows of a part of a `width`-wide BGRA buffer. */
export function cropPixels(
  source: Uint8Array,
  width: number,
  rect: { x: number; y: number; width: number; height: number },
): Uint8Array {
  const out = new Uint8Array(rect.width * rect.height * 4);
  for (let row = 0; row < rect.height; row++) {
    const from = ((rect.y + row) * width + rect.x) * 4;
    out.set(source.subarray(from, from + rect.width * 4), row * rect.width * 4);
  }
  return out;
}
