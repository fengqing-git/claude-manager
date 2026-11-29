import { FrameReceiver } from '../frames';
import { decompressSizePrepended } from '../lz4';
import type { Renderer } from '../renderer';
import { Surfaces } from '../surfaces';
import { cropPixels, encodeFrame } from './frameEncoder';
import { compressSizePrepended } from './lz4Compress';
import { paintWindow } from './syntheticScreen';

/** A surface id the harness never shows. */
const PERF_SURFACE = 900;
const ROUNDS = 7;
const BATCH_MS = 40;

export interface PerfCase {
  name: string;
  width: number;
  height: number;
  compressedBytes: number;
  /** Medians in milliseconds. */
  decodeMs: number;
  uploadMs: number;
  /** Upload until the GPU has the pixels (`finish`), which the page itself never waits for. */
  uploadFinishedMs: number;
  /** One frame message through the page's own receiver: parse, decode, upload, acknowledge. */
  receiveMs: number;
}

function median(values: number[]): number {
  const sorted = [...values].sort((a, b) => a - b);
  return Math.round((sorted[Math.floor(sorted.length / 2)] ?? 0) * 1000) / 1000;
}

/**
 * Milliseconds one run takes. WebKit rounds `performance.now()` to a millisecond, so short
 * work is run until a batch takes long enough to time.
 */
function time(run: () => void): number {
  let count = 0;
  const start = performance.now();
  let elapsed = 0;
  do {
    run();
    count++;
    elapsed = performance.now() - start;
  } while (elapsed < BATCH_MS || count < 2);
  return elapsed / count;
}

/** Decode and upload times of a full 2880 × 1800 frame and of typical small damage. */
export function measure(renderer: Renderer, canvas: HTMLCanvasElement): PerfCase[] {
  const gl =
    renderer.kind === '2d'
      ? null
      : (canvas.getContext(renderer.kind) as WebGL2RenderingContext | WebGLRenderingContext | null);
  const finish = () => gl?.finish();
  const width = 2880;
  const height = 1800;
  const screen = paintWindow(width / 2, height / 2, 2, 7);
  const cases = [
    { name: 'full 2880×1800', x: 0, y: 0, width, height },
    { name: 'text line 1200×64', x: 600, y: 900, width: 1200, height: 64 },
    { name: 'caret 4×40', x: 1240, y: 864, width: 4, height: 40 },
  ];
  const surfaces = new Surfaces(PERF_SURFACE);
  const receiver = new FrameReceiver({
    surfaces,
    renderer,
    acknowledge: () => {},
    onPixels: () => {},
  });
  renderer.resize(PERF_SURFACE, width, height);
  const results: PerfCase[] = [];
  for (const rect of cases) {
    const pixels = cropPixels(screen, width, rect);
    const block = compressSizePrepended(pixels);
    const output = new Uint8Array(pixels.length);
    const decode: number[] = [];
    const upload: number[] = [];
    const uploadFinished: number[] = [];
    const receive: number[] = [];
    const message = encodeFrame({ id: PERF_SURFACE, serial: 0, scale: 2, width, height }, [
      { ...rect, pixels },
    ]);
    for (let round = 0; round < ROUNDS; round++) {
      decode.push(time(() => decompressSizePrepended(block, pixels.length, output)));
      finish();
      upload.push(
        time(() => renderer.upload(PERF_SURFACE, rect.x, rect.y, rect.width, rect.height, output)),
      );
      finish();
      uploadFinished.push(
        time(() => {
          renderer.upload(PERF_SURFACE, rect.x, rect.y, rect.width, rect.height, output);
          finish();
        }),
      );
      receive.push(time(() => receiver.receive(message)));
      finish();
    }
    results.push({
      name: rect.name,
      width: rect.width,
      height: rect.height,
      compressedBytes: block.length,
      decodeMs: median(decode),
      uploadMs: median(upload),
      uploadFinishedMs: median(uploadFinished),
      receiveMs: median(receive),
    });
  }
  renderer.remove(PERF_SURFACE);
  return results;
}
