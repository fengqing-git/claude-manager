import { act, fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { approval, multi, noticeOf, question, single } from './testing/notices';
import { button, enter, field, onCards, open, pass, press, settle, type } from './testing/page';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const WHY = '拒絕的理由';
const OWN = '自己寫答案';

const sheets = import.meta.glob<string>('./**/*.css', {
  query: '?raw',
  import: 'default',
  eager: true,
});

/** A key on whatever has the focus. */
const key = (name: string) => fireEvent.keyDown(document.activeElement as Element, { key: name });

describe('the keyboard', () => {
  it('comes with a press in the field, and goes back with the answer or Escape', async () => {
    const { shell } = await open([approval('a')]);
    expect(shell.keyboards).toEqual([]);
    const reason = enter(WHY);
    await pass(100);
    expect(shell.keyboards).toEqual([true]);
    expect(reason).toHaveFocus();
    key('Escape');
    expect(shell.keyboards.at(-1)).toBe(false);
    expect(reason).not.toHaveFocus();

    enter(WHY);
    expect(shell.keyboards.at(-1)).toBe(true);
    type(WHY, 'no');
    key('Enter');
    await pass(100);
    expect(shell.keyboards.at(-1)).toBe(false);
  });

  it('picks an answer by its number, and goes back at once', async () => {
    const { shell } = await open([question('q', single)]);
    enter(OWN);
    key('ArrowUp');
    expect(button(/SQLite/)).toHaveFocus();
    key('1');
    expect(onCards().getByText('3 秒後送出')).toBeInTheDocument();
    await pass(0);
    // What is typed next is the other app's: no number of it picks another answer here.
    expect(shell.keyboards.at(-1)).toBe(false);
    expect(document.body).toHaveFocus();
    await settle();
    await press('撤回');
    await pass(10_000);
    expect(shell.calls).toEqual([]);
  });

  it('goes on to the next question', async () => {
    const { shell } = await open([question('q', single, multi)]);
    enter(OWN);
    key('ArrowUp');
    key('2');
    await pass(100);
    expect(screen.getByRole('checkbox', { name: /CSV/ })).toHaveFocus();
    expect(shell.keyboards).toEqual([true]);
  });

  it('stays with a warning, and comes back from it to the words', async () => {
    const { shell } = await open([approval('a')]);
    enter(WHY);
    type(WHY, 'once');
    await settle();
    act(() => button('允許').focus());
    await press('允許');
    expect(button('返回')).toHaveFocus();
    key('Escape');
    await pass(100);
    expect(field(WHY)).toHaveFocus();
    expect(field(WHY)).toHaveValue('once');
    expect(shell.calls).toEqual([]);
    expect(shell.keyboards.at(-1)).toBe(true);
  });

  it('writes numbers in the field like any other letter', async () => {
    const { shell } = await open([question('q', single)]);
    enter(OWN);
    key('2');
    await pass(5000);
    expect(shell.calls).toEqual([]);
  });

  it('opens the card it moves to; the focus alone, while it is elsewhere, opens none', async () => {
    const { shell } = await open([approval('a'), approval('b')]);
    const line = button('Work：brief of b');
    enter(WHY);
    act(() => shell.say({ kind: 'keyboard', hasIt: false }));
    act(() => line.focus());
    await settle();
    expect(line).toHaveAttribute('aria-expanded', 'false');

    enter(WHY);
    key('ArrowUp');
    await settle();
    expect(line).toHaveFocus();
    expect(line).not.toHaveAttribute('aria-expanded');
  });

  it('stops at a card that is all one button, and goes on from there', async () => {
    const body = { kind: 'quotaRestored', window: 'five_hour', waiting: 2 } as const;
    const told = noticeOf('q', body, { group: 'computer', answer: undefined });
    await open([approval('a'), told, approval('b')]);
    const [middle, top] = [button('Work：brief of q'), button('Work：brief of b')];
    enter(WHY);
    key('ArrowUp');
    await settle();
    expect(middle).toHaveFocus();
    expect(middle).not.toHaveAttribute('aria-expanded');
    key('ArrowUp');
    expect(top).toHaveFocus();
  });

  it('has a ring drawn around where it is only while it is here', () => {
    const drawn = Object.entries(sheets).flatMap(([path, css]) => {
      const rules = css.replace(/\/\*.*?\*\//gs, '').matchAll(/([^{}]*)\{([^{}]*)\}/g);
      return [...rules].flatMap(([, selectors = '', body = '']) =>
        /^\s*outline: none;\s*$/.test(body)
          ? []
          : selectors
              .split(',')
              .filter((selector) => selector.includes(':focus'))
              .map((selector) => `${path}: ${selector.trim()}`),
      );
    });
    expect(drawn.length).toBeGreaterThan(4);
    expect(drawn.filter((rule) => !rule.includes(':root[data-keyboard]'))).toEqual([]);
  });

  it('moves with the arrows, from one option to the next and on to the field', async () => {
    await open([question('q', single)]);
    act(() => button(/Postgres/).focus());
    key('ArrowDown');
    expect(button(/SQLite/)).toHaveFocus();
    key('ArrowDown');
    expect(field(OWN)).toHaveFocus();
    key('ArrowUp');
    expect(button(/SQLite/)).toHaveFocus();
  });
});
