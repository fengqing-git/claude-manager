import { describe, expect, it, vi } from 'vitest';
import { FrameReceiver } from './frames';
import { encodeFrame } from './harness/frameEncoder';
import { Surfaces } from './surfaces';

function receiver(maxSide = 16_384) {
  const surfaces = new Surfaces(1);
  const uploads: {
    id: number;
    x: number;
    y: number;
    width: number;
    height: number;
    pixels: number[];
  }[] = [];
  const acknowledged: [number, number][] = [];
  const order: string[] = [];
  const renderer = {
    resize: vi.fn(
      (_id: number, width: number, height: number) => width <= maxSide && height <= maxSide,
    ),
    upload: vi.fn(
      (id: number, x: number, y: number, width: number, height: number, pixels: Uint8Array) => {
        order.push('upload');
        uploads.push({ id, x, y, width, height, pixels: Array.from(pixels) });
      },
    ),
  };
  const onPixels = vi.fn(() => order.push('draw'));
  const frames = new FrameReceiver({
    surfaces,
    renderer,
    acknowledge: (id, serial) => {
      order.push('ack');
      acknowledged.push([id, serial]);
    },
    onPixels,
  });
  return { frames, surfaces, renderer, uploads, acknowledged, order, onPixels };
}

const pixels = (count: number, value: number) => new Uint8Array(count * 4).fill(value);

describe('FrameReceiver', () => {
  it('uploads every rectangle, then asks for a draw, then acknowledges', () => {
    const { frames, surfaces, uploads, acknowledged, order } = receiver();
    frames.receive(
      encodeFrame({ id: 1, serial: 4, scale: 2, width: 20, height: 10 }, [
        { x: 0, y: 0, width: 2, height: 1, pixels: pixels(2, 7) },
        { x: 18, y: 9, width: 2, height: 1, pixels: pixels(2, 9) },
      ]),
    );
    expect(uploads).toEqual([
      { id: 1, x: 0, y: 0, width: 2, height: 1, pixels: Array(8).fill(7) },
      { id: 1, x: 18, y: 9, width: 2, height: 1, pixels: Array(8).fill(9) },
    ]);
    expect(order).toEqual(['upload', 'upload', 'draw', 'ack']);
    expect(acknowledged).toEqual([[1, 4]]);
    expect(surfaces.get(1)?.buffer).toEqual({ width: 20, height: 10, scale: 2 });
  });

  it('shows new pixels of a surface’s first row to whoever draws over it', () => {
    const seen: [number, number, number[]][] = [];
    const frames = new FrameReceiver({
      surfaces: new Surfaces(1),
      renderer: { resize: () => true, upload: () => {} },
      acknowledge: () => {},
      onPixels: () => {},
      onFirstRow: (frame, rect, lent) => seen.push([frame.id, rect.x, Array.from(lent)]),
    });
    frames.receive(
      encodeFrame({ id: 1, serial: 4, scale: 2, width: 20, height: 10 }, [
        { x: 0, y: 1, width: 1, height: 1, pixels: pixels(1, 7) },
        { x: 18, y: 0, width: 2, height: 1, pixels: pixels(2, 9) },
      ]),
    );
    expect(seen).toEqual([[1, 18, Array(8).fill(9)]]);
  });

  it('takes two frames in a row before the next paint, a resize between, and acknowledges each in order', () => {
    const { frames, surfaces, renderer, uploads, acknowledged, order } = receiver();
    frames.receive(
      encodeFrame({ id: 1, serial: 7, scale: 2, width: 20, height: 10 }, [
        { x: 0, y: 0, width: 20, height: 10, pixels: pixels(200, 1) },
      ]),
    );
    frames.receive(
      encodeFrame({ id: 1, serial: 8, scale: 2, width: 24, height: 10 }, [
        { x: 0, y: 0, width: 24, height: 10, pixels: pixels(240, 2) },
      ]),
    );
    expect(renderer.resize.mock.calls).toEqual([
      [1, 20, 10],
      [1, 24, 10],
    ]);
    expect(uploads.map((upload) => upload.pixels[0])).toEqual([1, 2]);
    expect(order).toEqual(['upload', 'draw', 'ack', 'upload', 'draw', 'ack']);
    expect(acknowledged).toEqual([
      [1, 7],
      [1, 8],
    ]);
    expect(surfaces.get(1)?.buffer).toEqual({ width: 24, height: 10, scale: 2 });
  });

  it('keeps the exact scale of a frame Linux rendered at 125 %', () => {
    const { frames, surfaces, acknowledged } = receiver();
    frames.receive(
      encodeFrame({ id: 1, serial: 1, scale: 1.25, width: 1252, height: 877 }, [
        { x: 1251, y: 876, width: 1, height: 1, pixels: pixels(1, 1) },
      ]),
    );
    expect(surfaces.get(1)?.buffer).toEqual({ width: 1252, height: 877, scale: 1.25 });
    expect(acknowledged).toEqual([[1, 1]]);
  });

  it('keeps a popup’s pixels that arrive before its geometry', () => {
    const { frames, surfaces } = receiver();
    frames.receive(
      encodeFrame({ id: 5, serial: 1, scale: 1, width: 1, height: 1 }, [
        { x: 0, y: 0, width: 1, height: 1, pixels: pixels(1, 1) },
      ]),
    );
    expect(surfaces.get(5)?.buffer).toEqual({ width: 1, height: 1, scale: 1 });
    expect(surfaces.visible().map((surface) => surface.id)).toEqual([]);
  });

  it('skips a rectangle that is not valid LZ4 but keeps the rest and acknowledges', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const { frames, uploads, acknowledged } = receiver();
    const buffer = encodeFrame({ id: 1, serial: 2, scale: 1, width: 4, height: 4 }, [
      { x: 0, y: 0, width: 2, height: 2, pixels: pixels(4, 3) },
      { x: 2, y: 2, width: 2, height: 2, pixels: pixels(4, 5) },
    ]);
    const bytes = new Uint8Array(buffer);
    const headerLength = new DataView(buffer).getUint32(0, true);
    // The first block's size prefix now claims one pixel too many.
    bytes[4 + headerLength] = 20;
    frames.receive(buffer);
    expect(uploads.map((upload) => upload.x)).toEqual([2]);
    expect(acknowledged).toEqual([[1, 2]]);
    expect(warn).toHaveBeenCalledOnce();
  });

  it('acknowledges a frame whose header it refuses when the id and serial are readable', () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    const { frames, uploads, acknowledged, onPixels } = receiver();
    const json = new TextEncoder().encode(
      JSON.stringify({ id: 1, serial: 3, scale: 9, width: 1, height: 1, rects: [] }),
    );
    const bytes = new Uint8Array(4 + json.length);
    new DataView(bytes.buffer).setUint32(0, json.length, true);
    bytes.set(json, 4);
    frames.receive(bytes.buffer);
    frames.receive(new Uint8Array([1, 0]).buffer);
    expect(uploads).toEqual([]);
    expect(onPixels).not.toHaveBeenCalled();
    expect(acknowledged).toEqual([[1, 3]]);
  });

  it('acknowledges but does not show a buffer larger than the renderer holds', () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    const { frames, surfaces, uploads, acknowledged } = receiver(8);
    frames.receive(
      encodeFrame({ id: 1, serial: 1, scale: 1, width: 9, height: 1 }, [
        { x: 0, y: 0, width: 1, height: 1, pixels: pixels(1, 1) },
      ]),
    );
    expect(uploads).toEqual([]);
    expect(surfaces.get(1)?.buffer).toBeNull();
    expect(acknowledged).toEqual([[1, 1]]);
  });
});
