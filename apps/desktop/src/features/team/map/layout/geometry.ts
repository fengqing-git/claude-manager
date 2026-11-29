export interface Point {
  x: number;
  y: number;
}

/** Left, top, right, bottom. */
export interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export const EMPTY_BOX: Box = { left: 0, top: 0, right: 0, bottom: 0 };

export function boxAround(x: number, y: number, halfWidth: number, halfHeight = halfWidth): Box {
  return { left: x - halfWidth, top: y - halfHeight, right: x + halfWidth, bottom: y + halfHeight };
}

export function union(a: Box, b: Box): Box {
  return {
    left: Math.min(a.left, b.left),
    top: Math.min(a.top, b.top),
    right: Math.max(a.right, b.right),
    bottom: Math.max(a.bottom, b.bottom),
  };
}

export function unionAll(boxes: readonly Box[]): Box {
  const [first, ...rest] = boxes;
  return first ? rest.reduce(union, first) : EMPTY_BOX;
}

export function shift(box: Box, x: number, y: number): Box {
  return { left: box.left + x, top: box.top + y, right: box.right + x, bottom: box.bottom + y };
}

export function inflate(box: Box, by: number): Box {
  return {
    left: box.left - by,
    top: box.top - by,
    right: box.right + by,
    bottom: box.bottom + by,
  };
}

export function overlaps(a: Box, b: Box): boolean {
  return a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
}

export const widthOf = (box: Box) => box.right - box.left;
export const heightOf = (box: Box) => box.bottom - box.top;
export const centreOf = (box: Box): Point => ({
  x: (box.left + box.right) / 2,
  y: (box.top + box.bottom) / 2,
});

/**
 * How far `moving`, placed at the origin and moved along the unit vector `(ux, uy)`, must go to
 * clear `fixed` by `gap`: the first of the four sides it can pass that it reaches.
 */
export function clearance(fixed: Box, moving: Box, ux: number, uy: number, gap: number): number {
  const candidates: number[] = [];
  const EPSILON = 1e-6;
  if (ux > EPSILON) candidates.push((fixed.right + gap - moving.left) / ux);
  if (ux < -EPSILON) candidates.push((fixed.left - gap - moving.right) / ux);
  if (uy > EPSILON) candidates.push((fixed.bottom + gap - moving.top) / uy);
  if (uy < -EPSILON) candidates.push((fixed.top - gap - moving.bottom) / uy);
  const valid = candidates.filter((distance) => distance >= 0);
  return valid.length > 0 ? Math.min(...valid) : 0;
}

/** FNV-1a: the same id always prefers the same place. */
export function hashOf(text: string): number {
  let hash = 0x811c9dc5;
  for (let index = 0; index < text.length; index += 1) {
    hash ^= text.charCodeAt(index);
    hash = Math.imul(hash, 0x01000193);
  }
  return hash >>> 0;
}

const WIDE = /[ᄀ-ᅟ⺀-꓏가-힣豈-﫿︰-﹏＀-｠]/;

/** A text's width in the interface font, estimated: layout runs before anything is drawn. */
export function textWidth(text: string, size: number): number {
  let width = 0;
  for (const character of text) {
    if (WIDE.test(character)) width += size;
    else if (character === ' ') width += size * 0.28;
    else if (/[A-Z]/.test(character)) width += size * 0.64;
    else if (/[ilj.,:;'|!]/.test(character)) width += size * 0.3;
    else width += size * 0.56;
  }
  return width;
}

export const radians = (degrees: number) => (degrees * Math.PI) / 180;

export function polar(radius: number, degrees: number): Point {
  const angle = radians(degrees);
  return { x: radius * Math.cos(angle), y: radius * Math.sin(angle) };
}

export const lerp = (from: number, to: number, share: number) => from + (to - from) * share;
