import { describe, expect, it } from 'vitest';
import { isShort } from './short';

describe('a text of a line or two', () => {
  it.each([
    ['', true],
    ['新使用者第一次登入，要用哪一種方式？', true],
    ['Restores the test database to yesterday’s backup, then runs the import again', true],
    ['第一行\n第二行', true],
    ['一\n二\n三', false],
    ['問'.repeat(43), false],
    ['word '.repeat(17), false],
  ])('%j: %s', (text, is) => {
    expect(isShort(text)).toBe(is);
  });
});
