import { type Glyph, type Hue, iconSvg } from './images';

/** The pictures a developer sends in the browser preview, one after another. */
const LOOKS: readonly (readonly [Hue, Glyph])[] = [
  ['teal', 'radar'],
  ['purple', 'pulse'],
  ['orange', 'globe'],
  ['blue', 'chart'],
];

/** Where the store serves the developer's `count`th picture, as `store.image` takes it. */
export function developerAvatarPath(count: number): string {
  return `avatars/developer-${count}.svg`;
}

/** The picture at a path `developerAvatarPath` gave, or `null`. */
export function developerAvatarOf(path: string): string | null {
  const count = /^avatars\/developer-(\d+)\.svg$/.exec(path)?.[1];
  if (count === undefined) return null;
  const look = LOOKS[Number(count) % LOOKS.length] ?? LOOKS[0];
  return look ? iconSvg(...look) : null;
}
