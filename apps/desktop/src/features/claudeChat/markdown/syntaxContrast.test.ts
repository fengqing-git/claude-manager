import { describe, expect, it } from 'vitest';
import { parseHex } from '@/features/wallpaper/surfaces';
import { contrast, over, type Rgb } from '@/features/wallpaper/tones';
import chatCss from '../chatTheme.css?raw';

const AA = 4.5;
const WHITE: Rgb = [255, 255, 255];
/** A code block's backing without a wallpaper: the inset tint over the chat's card. */
const CODE_BACKING: Record<'light' | 'dark', Rgb> = {
  light: [0xf5, 0xf5, 0xf7],
  dark: over(WHITE, 0.055, over(WHITE, 0.035, [0x1e, 0x1e, 0x20])),
};

function rootBlock(source: string): string {
  const start = source.indexOf(':root {');
  return source.slice(start, source.indexOf('\n}', start));
}

describe('code colors without a wallpaper', () => {
  const root = rootBlock(chatCss);
  const colors = [
    ...root.matchAll(/(--cc-syntax-[a-z]+):\s*light-dark\((#[0-9a-f]{6}),\s*(#[0-9a-f]{6})\)/g),
  ];

  it('name every kind the highlighter colors', () => {
    expect(colors.map((match) => match[1]).sort()).toEqual(
      ['attr', 'comment', 'keyword', 'meta', 'number', 'string', 'title', 'type'].map(
        (name) => `--cc-syntax-${name}`,
      ),
    );
  });

  it('keep every syntax color at AA on a code block, light and dark', () => {
    for (const [, name, light, dark] of colors) {
      expect(
        contrast(parseHex(light ?? '') as Rgb, CODE_BACKING.light),
        name,
      ).toBeGreaterThanOrEqual(AA);
      expect(contrast(parseHex(dark ?? '') as Rgb, CODE_BACKING.dark), name).toBeGreaterThanOrEqual(
        AA,
      );
    }
  });
});
