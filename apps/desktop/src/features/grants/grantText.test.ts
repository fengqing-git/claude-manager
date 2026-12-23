import type { TFunction } from 'i18next';
import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { joinedCjk } from '@/lib/format';
import tokens from '@/ui/tokens.css?raw';
import { clockOf, countdownOf, nameInTitle, namesOf, refusedText, sourceText } from './grantText';
import barCss from './SessionBar.module.css?raw';

describe('namesOf', () => {
  it('makes one line of plain text of each, as long as the daemon lets it be', () => {
    const names = namesOf({
      name: `${'長'.repeat(50)}`,
      peerLabel: '  Mia\n\tChen\u202e ',
      peerDetail: 'd'.repeat(200),
    });
    expect(names.plugin).toBe(`${'長'.repeat(39)}…`);
    expect(names.peer).toBe('Mia Chen');
    expect(names.detail).toHaveLength(160);
    expect(namesOf({ name: 'x', peerLabel: 'y' }).detail).toBe('');
  });
});

describe('nameInTitle', () => {
  it('keeps a name in one piece, and short', () => {
    expect(nameInTitle('Mia Chen')).toBe('Mia\u00a0Chen');
    expect(joinedCjk(`已斷開 ${nameInTitle('佐藤 遥')}`)).toBe('已斷開佐藤\u00a0遥');
    expect(nameInTitle('長'.repeat(24))).toBe('長'.repeat(24));
    expect(nameInTitle('長'.repeat(25))).toBe(`${'長'.repeat(23)}…`);
  });

  it('takes the marks away that would end the quotation around it', () => {
    expect(nameInTitle('客服」看記錄，不讓「任何人')).toBe('客服看記錄，不讓任何人');
    expect(nameInTitle('a”b“c"d『e』f「g」h«i»')).toBe('abcdefghi');
    expect(nameInTitle('O’Brien')).toBe('O’Brien');
  });
});

describe('sourceText', () => {
  it.each([
    ['zh-CN', '官方示例', '并肩工作（官方）'],
    ['zh-TW', '官方範例', '并肩工作（官方）'],
    ['en', 'Official Sample', '并肩工作 (official)'],
    ['ja', '公式サンプル', '并肩工作（公式）'],
  ] as const)('says “official” once in %s', async (language, itself, another) => {
    await i18n.changeLanguage(language);
    expect(sourceText(itself, i18n.t)).toBe(itself);
    expect(sourceText('并肩工作', i18n.t)).toBe(another);
    // A name in another language than the app's says it just as well.
    expect(sourceText('Official Sample', i18n.t)).toBe('Official Sample');
    // Part of another word says nothing.
    expect(sourceText('Unofficially', i18n.t)).toMatch(/^Unofficially.+/);
  });
});

describe('refusedText', () => {
  const t = ((key: string) => key) as unknown as TFunction;

  it('says what a refused method would have done', () => {
    expect(refusedText('prefs.update', t)).toBe('grants.refused.voiceSettings');
    expect(refusedText('voice.setKey', t)).toBe('grants.refused.voice');
    expect(refusedText('instance.delete', t)).toBe('grants.refused.deleteAccount');
    expect(refusedText('instance.deleteAll', t)).toBeNull();
  });
});

describe('clocks', () => {
  it('keeps its width from the first second to the last hour', () => {
    expect([0, 1_999, 754_000, 8 * 3_600_000].map(clockOf)).toEqual([
      '00:00:00',
      '00:00:01',
      '00:12:34',
      '08:00:00',
    ]);
    expect(clockOf(-5_000)).toBe('00:00:00');
  });

  it('counts down in minutes and seconds', () => {
    expect([90, 60, 9, 0].map(countdownOf)).toEqual(['1:30', '1:00', '0:09', '0:00']);
  });
});

type Rgb = readonly [number, number, number];

function token(name: string): Rgb {
  const value = new RegExp(`${name}: #([0-9a-f]{6});`).exec(tokens)?.[1];
  if (!value) throw new Error(`no ${name}`);
  return [0, 2, 4].map((at) => Number.parseInt(value.slice(at, at + 2), 16)) as unknown as Rgb;
}

const blend = (over: Rgb, under: Rgb, share: number): Rgb =>
  over.map((channel, at) => channel * share + (under[at] ?? 0) * (1 - share)) as unknown as Rgb;

function luminance(color: Rgb): number {
  const [r = 0, g = 0, b = 0] = color.map((channel) => {
    const share = channel / 255;
    return share <= 0.04045 ? share / 12.92 : ((share + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: Rgb, b: Rgb): number {
  const [light = 0, dark = 0] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
}

describe('the session bar', () => {
  const ground = token('--color-warn-fill');
  const words = token('--color-warn-fill-text');

  it('keeps its words at 4.5:1 and more', () => {
    expect(contrast(words, ground)).toBeGreaterThanOrEqual(4.5);
  });

  it('keeps its button at 4.5:1 and more, pressed too', () => {
    const ink = /--color-warn-fill\) (\d+)%, black/.exec(barCss)?.[1];
    const fills = [...barCss.matchAll(/--color-warn-fill\) (\d+)%, #ffffff/g)].map(([, share]) =>
      blend(ground, [255, 255, 255], Number(share) / 100),
    );
    expect(ink).toBeDefined();
    expect(fills).toHaveLength(2);
    const label = blend(ground, [0, 0, 0], Number(ink) / 100);
    for (const fill of [[255, 255, 255] as const, ...fills]) {
      expect(contrast(label, fill)).toBeGreaterThanOrEqual(4.5);
    }
  });
});
