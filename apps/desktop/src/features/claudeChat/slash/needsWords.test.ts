import routes from '@slashRoutes';
import { describe, expect, it } from 'vitest';
import { needsWords } from './needsWords';

describe('needsWords', () => {
  it('is for a command that does nothing alone, in any case', () => {
    for (const name of ['btw', 'cd', 'BTW']) expect(needsWords(name)).toBe(true);
    expect(needsWords('compact')).toBe(false);
  });

  it('holds none that answers when typed alone, here or on a screen of the terminal', () => {
    const alone = [...Object.keys(routes.inView), ...routes.terminalScreensAlone];
    expect(alone.filter(needsWords)).toEqual([]);
    // The screen of `/btw` answers its words: alone, it only says how it is used.
    expect(routes.terminalScreens.filter(needsWords)).toEqual(['btw']);
  });
});
