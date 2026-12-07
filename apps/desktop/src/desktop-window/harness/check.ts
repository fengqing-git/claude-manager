import type { DesktopWindow } from '../desktopWindow';
import { isDrawnForCanvas } from '../renderer';
import { encodeFrame } from './frameEncoder';
import { bufferSide, fill, roundTopCorners, screenScale } from './syntheticScreen';

// Draws known pixels through the page's own path and reads the canvas back: BGRA order,
// premultiplied blending of a popup, pixel-exact placement at the window's scale, and the
// toplevel's transparent rounded corners landing on its own edge colour, never black.

const CHECK_TOPLEVEL = 1;
const CHECK_POPUP = 3;
const CORNER_RADIUS = 8;
const EDGE = [0x80, 0x40, 0x20, 255];

export interface CheckResult {
  name: string;
  expected: number[];
  actual: number[];
  ok: boolean;
}

export function runPixelCheck(desktop: DesktopWindow, canvas: HTMLCanvasElement): CheckResult[] {
  const scale = screenScale();
  const toBuffer = (logical: number) => Math.round(logical * scale);
  const width = bufferSide(200, scale);
  const height = bufferSide(120, scale);
  const toplevel = new Uint8Array(width * height * 4);
  fill(
    toplevel,
    width,
    { x: 0, y: 0, width, height },
    { blue: 0x20, green: 0x40, red: 0x80, alpha: 255 },
  );
  fill(
    toplevel,
    width,
    { x: toBuffer(20), y: 0, width: toBuffer(10), height: toBuffer(10) },
    {
      blue: 255,
      green: 0,
      red: 0,
      alpha: 255,
    },
  );
  roundTopCorners(toplevel, width, toBuffer(CORNER_RADIUS));
  // A one-pixel checkerboard survives only if buffer pixels land on device pixels.
  for (let y = 0; y < 8; y++) {
    for (let x = 0; x < 8; x++) {
      const index = ((toBuffer(100) + y) * width + toBuffer(100) + x) * 4;
      const value = (x + y) % 2 ? 255 : 0;
      toplevel.set([value, value, value, 255], index);
    }
  }
  desktop.handle({
    type: 'surface',
    id: CHECK_TOPLEVEL,
    role: 'toplevel',
    parent: null,
    x: 0,
    y: 0,
    width: 200,
    height: 120,
  });
  desktop.handle(
    encodeFrame({ id: CHECK_TOPLEVEL, serial: 1, scale, width, height }, [
      { x: 0, y: 0, width, height, pixels: toplevel },
    ]),
  );

  const popupWidth = bufferSide(40, scale);
  const popupHeight = bufferSide(20, scale);
  const popup = new Uint8Array(popupWidth * popupHeight * 4);
  // White at half opacity, premultiplied.
  fill(
    popup,
    popupWidth,
    { x: 0, y: 0, width: popupWidth, height: popupHeight },
    {
      blue: 128,
      green: 128,
      red: 128,
      alpha: 128,
    },
  );
  desktop.handle({
    type: 'surface',
    id: CHECK_POPUP,
    role: 'popup',
    parent: CHECK_TOPLEVEL,
    x: 40,
    y: 30,
    width: 40,
    height: 20,
  });
  desktop.handle(
    encodeFrame({ id: CHECK_POPUP, serial: 1, scale, width: popupWidth, height: popupHeight }, [
      { x: 0, y: 0, width: popupWidth, height: popupHeight, pixels: popup },
    ]),
  );

  desktop.painter.draw();
  const read = reader(desktop, canvas);
  const ratio = canvas.width / canvas.getBoundingClientRect().width;
  const inset = desktop.topInset;
  /** A point of the window, in logical pixels. */
  const atWindow = (x: number, y: number) => read(Math.floor(x * ratio), Math.floor(y * ratio));
  /** A point of the toplevel, below the title strip. */
  const at = (x: number, y: number) => atWindow(x, y + inset);
  const blended = (under: number) => Math.round(128 + (under * 127) / 255);
  const results: CheckResult[] = [
    { name: 'blue stays blue (BGRA swizzle)', expected: [0, 0, 255, 255], actual: at(25, 5) },
    { name: 'toplevel color', expected: EDGE, actual: at(30, 60) },
    {
      name: 'transparent top-left corner in the edge colour',
      expected: EDGE,
      actual: at(0.5, 0.5),
    },
    {
      name: 'transparent top-right corner in the edge colour',
      expected: EDGE,
      actual: at(199.5, 0.5),
    },
    { name: 'window beyond the toplevel in the edge colour', expected: EDGE, actual: at(400, 60) },
    {
      name: 'half-white popup over the toplevel',
      expected: [blended(0x80), blended(0x40), blended(0x20), 255],
      actual: at(50, 35),
    },
    { name: 'toplevel beside the popup', expected: [0x80, 0x40, 0x20, 255], actual: at(85, 35) },
    ...(inset > 0
      ? [
          {
            name: 'title strip repeats the top row (blue block)',
            expected: [0, 0, 255, 255],
            actual: atWindow(25, inset / 2),
          },
          { name: 'title strip repeats the top row', expected: EDGE, actual: atWindow(60, 1) },
          {
            name: 'title strip over a transparent corner in the edge colour',
            expected: EDGE,
            actual: atWindow(0.5, inset / 2),
          },
        ]
      : []),
  ].map((check) => ({ ...check, ok: close(check.expected, check.actual) }));

  if (isDrawnForCanvas(scale, ratio, canvas.width)) {
    const base = toBuffer(100);
    const top = base + toBuffer(inset);
    const actual = [0, 1, 2, 3].map((step) => read(base + step, top)[0] ?? -1);
    const expected = [0, 255, 0, 255];
    results.push({
      name: 'one buffer pixel per device pixel',
      expected,
      actual,
      ok: close(expected, actual),
    });
  }
  desktop.handle({ type: 'closed', id: CHECK_POPUP });
  return results;
}

function close(expected: number[], actual: number[]): boolean {
  return expected.every((value, index) => Math.abs(value - (actual[index] ?? -999)) <= 2);
}

/** Reads one device pixel as RGBA, top-left origin. */
function reader(
  desktop: DesktopWindow,
  canvas: HTMLCanvasElement,
): (x: number, y: number) => number[] {
  const kind = desktop.renderer.kind;
  if (kind === '2d') {
    const context = canvas.getContext('2d');
    return (x, y) => Array.from(context?.getImageData(x, y, 1, 1).data ?? []);
  }
  const gl = canvas.getContext(kind) as WebGL2RenderingContext | WebGLRenderingContext | null;
  return (x, y) => {
    const pixel = new Uint8Array(4);
    gl?.readPixels(x, canvas.height - 1 - y, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
    return Array.from(pixel);
  };
}
