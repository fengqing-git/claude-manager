import { afterEach, describe, expect, it } from 'vitest';
import { hasOpened, pressOf } from './openedByHand';

const ROWS = {};

function draw(html: string): { log: Element; button: Element } {
  document.body.innerHTML = `<div id="log">${html}</div><div id="menu"></div>`;
  const log = document.querySelector('#log');
  const button = log?.querySelector('button');
  if (!log || !button) throw new Error('nothing drawn');
  return { log, button };
}

afterEach(() => {
  document.body.innerHTML = '';
});

describe('a press in the conversation', () => {
  it.each([
    ['a row', 'aria-controls="panel"', true],
    ['a fold that names nothing', '', true],
    ['a menu outside it', 'aria-controls="menu"', false],
  ])('that opens %s', (_, attributes, isOpened) => {
    const { log, button } = draw(
      `<button aria-expanded="false" ${attributes}></button><p id="panel"></p>`,
    );
    const press = pressOf(button, 100, ROWS);
    if (!press) throw new Error('no press');
    expect(hasOpened(press, log, 180, ROWS)).toBe(false);
    button.setAttribute('aria-expanded', 'true');
    expect(hasOpened(press, log, 100, ROWS)).toBe(false);
    expect(hasOpened(press, log, 180, {})).toBe(isOpened);
  });

  it('that makes its fold go away opened it, unless new rows came', () => {
    const { log, button } = draw('<button></button>');
    const press = pressOf(button, 100, ROWS);
    if (!press) throw new Error('no press');
    button.remove();
    expect(hasOpened(press, log, 180, ROWS)).toBe(true);
    expect(hasOpened(press, log, 180, {})).toBe(false);
  });

  it('is none away from its buttons', () => {
    expect(pressOf(draw('<button></button>').log, 100, ROWS)).toBeNull();
  });
});
