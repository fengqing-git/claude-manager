import type { FrameHeader, FrameRect } from '../protocol';

export type Ink = 'dark' | 'light';

/** Along a window's upper edge, in logical pixels: from its right end, and how wide. */
export interface Span {
  right: number;
  width: number;
}

/** On a luminance above this dark ink stands out more, below it light ink does. */
const MIDDLE = 0.19;
const SAMPLES = 5;

/**
 * Which ink stands out from a frame's first row of pixels in `span`; null when `rect`, whose
 * `pixels` are blue, green, red and alpha, has none of them.
 */
export function inkOver(
  frame: Pick<FrameHeader, 'width' | 'scale'>,
  rect: Pick<FrameRect, 'x' | 'y' | 'width'>,
  pixels: Uint8Array,
  span: Span,
): Ink | null {
  if (rect.y !== 0) return null;
  let sum = 0;
  let count = 0;
  for (let sample = 0; sample < SAMPLES; sample++) {
    const fromRight = span.right + (span.width * (sample + 0.5)) / SAMPLES;
    const column = Math.floor(frame.width - fromRight * frame.scale) - rect.x;
    if (column < 0 || column >= rect.width) continue;
    const [blue = 0, green = 0, red = 0] = pixels.subarray(4 * column, 4 * column + 3);
    sum += 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue);
    count++;
  }
  if (count === 0) return null;
  return sum / count > MIDDLE ? 'dark' : 'light';
}

function linear(channel: number): number {
  return (channel / 255) ** 2.2;
}
