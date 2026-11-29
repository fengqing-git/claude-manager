import { afterEach, describe, expect, it } from 'vitest';
import { forgetStartsAsked, mayAskStart } from './startLimits';
import { MAX_STARTS, START_WINDOW_MS, subSessionCaps } from './subSessionModel';

afterEach(() => forgetStartsAsked());

describe('the starts one account may ask for', () => {
  it('are a few in a while, each account its own, and more once the while has passed', () => {
    for (let index = 0; index < MAX_STARTS; index += 1) {
      expect(mayAskStart(1, MAX_STARTS, 1000)).toBe(true);
    }
    expect(mayAskStart(1, MAX_STARTS, 2000)).toBe(false);
    expect(mayAskStart(2, MAX_STARTS, 2000)).toBe(true);
    // A refused ask is not counted: the window runs from the first that went.
    expect(mayAskStart(1, MAX_STARTS, 1000 + START_WINDOW_MS - 1)).toBe(false);
    expect(mayAskStart(1, MAX_STARTS, 1000 + START_WINDOW_MS)).toBe(true);
  });

  it('are as many as the account’s cap allows', () => {
    for (let index = 0; index < 20; index += 1) expect(mayAskStart(1, 20, 1000)).toBe(true);
    expect(mayAskStart(1, 20, 1000)).toBe(false);
  });
});

describe('an account’s sub-session caps', () => {
  it('are the defaults on automatic', () => {
    expect(subSessionCaps(null)).toEqual({ children: 8, account: 12, starts: 8 });
  });

  it('follow the number set, with starts never fewer than the default', () => {
    expect(subSessionCaps(2)).toEqual({ children: 2, account: 2, starts: 8 });
    expect(subSessionCaps(8)).toEqual({ children: 8, account: 8, starts: 8 });
    expect(subSessionCaps(20)).toEqual({ children: 20, account: 20, starts: 20 });
    expect(subSessionCaps(1024)).toEqual({ children: 1024, account: 1024, starts: 1024 });
  });
});
