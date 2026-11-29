/** An sRGB color, 0–255 per channel. */
export type Rgb = readonly [number, number, number];

/** The extremes of a picture once it is shrunk to a coarse grid: what text could sit on. */
export interface Tones {
  brightest: Rgb;
  darkest: Rgb;
}

/** Before a picture is measured: anything from black to white could be behind the text. */
export const UNKNOWN_TONES: Tones = { brightest: [255, 255, 255], darkest: [0, 0, 0] };

function linear(channel: number): number {
  const value = channel / 255;
  return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
}

/** WCAG 2 relative luminance. */
export function luminance([red, green, blue]: Rgb): number {
  return 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue);
}

/** WCAG 2 contrast ratio, 1–21. */
export function contrast(first: Rgb, second: Rgb): number {
  const [one, two] = [luminance(first), luminance(second)];
  return (Math.max(one, two) + 0.05) / (Math.min(one, two) + 0.05);
}

/** `top` at `alpha` over `bottom`, mixed in sRGB as browsers composite. */
export function over(top: Rgb, alpha: number, bottom: Rgb): Rgb {
  const mix = (index: 0 | 1 | 2) => top[index] * alpha + bottom[index] * (1 - alpha);
  return [mix(0), mix(1), mix(2)];
}

/**
 * The least opacity of `fill` over `backdrop` at which `text` reaches `ratio`; 1 when even a
 * solid fill can't. Contrast only grows as the fill thickens, so halving the range converges.
 */
export function coverFor(text: Rgb, fill: Rgb, backdrop: Rgb, ratio: number): number {
  if (contrast(text, backdrop) >= ratio) return 0;
  if (contrast(text, fill) < ratio) return 1;
  let low = 0;
  let high = 1;
  for (let step = 0; step < 24; step += 1) {
    const middle = (low + high) / 2;
    if (contrast(text, over(fill, middle, backdrop)) >= ratio) high = middle;
    else low = middle;
  }
  return high;
}

/** `text` moved toward black or white, whichever reads better on `backdrop`, until it reaches `ratio`. */
export function legible(text: Rgb, backdrop: Rgb, ratio: number): Rgb {
  if (contrast(text, backdrop) >= ratio) return text;
  const black: Rgb = [0, 0, 0];
  const white: Rgb = [255, 255, 255];
  const target = contrast(black, backdrop) > contrast(white, backdrop) ? black : white;
  let low = 0;
  let high = 1;
  for (let step = 0; step < 24; step += 1) {
    const middle = (low + high) / 2;
    if (contrast(over(target, middle, text), backdrop) >= ratio) high = middle;
    else low = middle;
  }
  return over(target, high, text);
}

/** The brightest and darkest pixels of RGBA data, by luminance; transparent ones don't count. */
export function tonesOf(pixels: ArrayLike<number>): Tones {
  let brightest: Rgb | null = null;
  let darkest: Rgb | null = null;
  let high = -1;
  let low = 2;
  for (let index = 0; index + 3 < pixels.length; index += 4) {
    if (pixels[index + 3] === 0) continue;
    const color: Rgb = [pixels[index] ?? 0, pixels[index + 1] ?? 0, pixels[index + 2] ?? 0];
    const value = luminance(color);
    if (value > high) {
      high = value;
      brightest = color;
    }
    if (value < low) {
      low = value;
      darkest = color;
    }
  }
  return brightest && darkest ? { brightest, darkest } : UNKNOWN_TONES;
}

/** `#rrggbb` for an sRGB color, rounding each channel. */
export function hex(color: Rgb): string {
  return `#${color
    .map((channel) =>
      Math.round(Math.min(255, Math.max(0, channel)))
        .toString(16)
        .padStart(2, '0'),
    )
    .join('')}`;
}
