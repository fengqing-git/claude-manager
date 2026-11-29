import { describe, expect, it } from 'vitest';
import { missingFor, phoneLevel, turnsOffWith, withSwitch } from './switchRules';

const all = { canSend: true, canAnswer: true, canUseFullAccess: true, canStartStop: true };
const viewOnly = { canSend: false, canAnswer: false, canUseFullAccess: false, canStartStop: false };

describe('a phone’s switches, each over the one before', () => {
  it('names what a switch still needs, from the bottom up', () => {
    expect(missingFor(viewOnly, 'canSend')).toEqual([]);
    expect(missingFor(viewOnly, 'canAnswer')).toEqual(['canSend']);
    expect(missingFor(viewOnly, 'canUseFullAccess')).toEqual(['canSend', 'canAnswer']);
    expect(missingFor({ ...all, canAnswer: false }, 'canUseFullAccess')).toEqual(['canAnswer']);
  });

  it('names what goes off with a switch: only what builds on it and is on', () => {
    expect(turnsOffWith(all, 'canSend')).toEqual(['canAnswer', 'canUseFullAccess', 'canStartStop']);
    expect(
      turnsOffWith({ ...all, canUseFullAccess: false, canStartStop: false }, 'canSend'),
    ).toEqual(['canAnswer']);
    expect(turnsOffWith(all, 'canAnswer')).toEqual(['canUseFullAccess']);
    expect(turnsOffWith(all, 'canUseFullAccess')).toEqual([]);
    expect(turnsOffWith(all, 'canStartStop')).toEqual([]);
  });

  it('turns off what builds on a switch turned off, as the daemon does', () => {
    expect(withSwitch(all, 'canSend', false)).toEqual(viewOnly);
    expect(withSwitch(all, 'canAnswer', false)).toEqual({
      canSend: true,
      canAnswer: false,
      canUseFullAccess: false,
      canStartStop: true,
    });
    expect(withSwitch(viewOnly, 'canSend', true)).toEqual({ ...viewOnly, canSend: true });
  });

  it('lets starting and stopping accounts build on sending alone', () => {
    expect(missingFor(viewOnly, 'canStartStop')).toEqual(['canSend']);
    expect(missingFor({ ...viewOnly, canSend: true }, 'canStartStop')).toEqual([]);
    expect(withSwitch({ ...viewOnly, canSend: true }, 'canStartStop', true)).toEqual({
      ...viewOnly,
      canSend: true,
      canStartStop: true,
    });
    expect(withSwitch(viewOnly, 'canStartStop', true).canStartStop).toBe(false);
  });

  it('says in a word how much a phone may do', () => {
    expect(phoneLevel(viewOnly)).toBe('viewOnly');
    expect(phoneLevel({ ...viewOnly, canSend: true })).toBe('send');
    expect(phoneLevel({ ...all, canUseFullAccess: false })).toBe('sendAndAnswer');
    expect(phoneLevel(all)).toBe('fullAccess');
  });
});
