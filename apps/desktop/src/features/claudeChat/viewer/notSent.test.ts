import { describe, expect, it } from 'vitest';
import { notSentKey, whyNotSent } from './notSent';

describe('why a message did not go', () => {
  it('names a lost connection and an account that is stopped', () => {
    expect(whyNotSent({ code: 'disconnected', message: 'gone' })).toBe('disconnected');
    expect(
      whyNotSent({ code: 'instance_not_running', message: 'off', params: { account: 'Work' } }),
    ).toBe('accountStopped');
  });

  it('has no words of its own for anything else', () => {
    expect(whyNotSent({ code: 'internal', message: 'oops' })).toBe('');
    expect(notSentKey('held by a hook')).toBeNull();
    expect(notSentKey('')).toBeNull();
  });
});
