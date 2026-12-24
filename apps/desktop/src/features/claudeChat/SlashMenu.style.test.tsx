import { act, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { contrast, type Rgb } from '@/features/wallpaper/tones';
import { renderWithProviders } from '@/test/renderWithProviders';
import tokens from '@/ui/tokens.css?raw';
import { patchChat, showChat } from './chatTestKit';
import { SlashMenu, useSlashMenu } from './SlashMenu';
import raw from './SlashMenu.module.css?raw';

const TAB = 'tab';
const css = `\n${raw}`;

/** What the first rule written for exactly `selector` declares for `property`. */
function declared(selector: string, property: string): string {
  const start = css.indexOf(`\n${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  const rule = css.slice(start, css.indexOf('}', start));
  return new RegExp(`\\n\\s*${property}: ([^;]+);`).exec(rule)?.[1] ?? '';
}

const pixels = (selector: string, property: string) =>
  Number(/(\d+)px/.exec(declared(selector, property))?.[1]);

/** The light and the dark color a token of the form `light-dark(#…, #…)` stands for. */
function lightDark(value: string): [Rgb, Rgb] {
  const name = /^var\((--[\w-]+)\)$/.exec(value)?.[1];
  const pair = new RegExp(`\\n  ${name}: light-dark\\((#\\w{6}), (#\\w{6})\\)`).exec(tokens);
  expect(pair, value).not.toBeNull();
  const rgb = (hex = ''): Rgb => {
    const [red = 0, green = 0, blue = 0] = [1, 3, 5].map((at) =>
      Number.parseInt(hex.slice(at, at + 2), 16),
    );
    return [red, green, blue];
  };
  return [rgb(pair?.[1]), rgb(pair?.[2])];
}

function Menu({ text }: { text: string }) {
  const slash = useSlashMenu(TAB, text, text.length, false);
  return <SlashMenu slash={slash} onPick={vi.fn()} />;
}

describe('how the slash menu looks', () => {
  let sheet: HTMLStyleElement;

  beforeEach(() => {
    showChat(TAB);
    sheet = document.createElement('style');
    sheet.textContent = css.slice(0, css.indexOf('@container'));
    document.head.append(sheet);
  });

  afterEach(() => sheet.remove());

  /** The room before `Tab` on the highlighted row. */
  async function roomBeforeTab(text: string, name: string): Promise<string> {
    act(() => patchChat(TAB, { commands: [{ name, description: '' }] }));
    renderWithProviders(<Menu text={text} />);
    return getComputedStyle(await screen.findByText('Tab')).marginLeft;
  }

  it('sets a key apart from the words of the one before it', async () => {
    expect(await roomBeforeTab('/comp', 'compact')).toBe('4px');
  });

  it('keeps two keys that do the same together', async () => {
    expect(await roomBeforeTab('/bt', 'btw')).not.toBe('4px');
  });

  it('leaves nothing of the keys in view under a name that takes the row', () => {
    expect(declared('.name', 'line-height')).toBe(declared('.row', 'height'));
  });

  it('says what a command does in words that can be read, light and dark', () => {
    expect(declared('.tip', 'background')).toBe(declared('.list', 'background'));
    const [light, dark] = lightDark(declared('.tip', 'color'));
    const [day, night] = lightDark('var(--color-surface-raised)');
    expect(contrast(light, day)).toBeGreaterThan(7);
    expect(contrast(dark, night)).toBeGreaterThan(7);
  });

  it('says it inside the message box: beside the menu, or above where too little is left', () => {
    const beside = pixels('.slash', 'left') + pixels('.slash', 'width') + pixels('.beside', 'left');
    const taken = Number(/100cqi - (\d+)px/.exec(declared('.tip', 'max-width'))?.[1]);
    const narrow = Number(/@container composer \(width < (\d+)px\)/.exec(css)?.[1]);
    expect(taken).toBeGreaterThan(beside);
    expect(narrow - taken).toBeGreaterThanOrEqual(180);
  });

  it('shows only the start of a description that would fill a page', () => {
    expect(Number(declared('.description', '-webkit-line-clamp'))).toBeLessThanOrEqual(8);
    expect(declared('.description', 'overflow')).toBe('hidden');
  });
});
