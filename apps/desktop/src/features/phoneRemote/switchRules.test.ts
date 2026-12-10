import { describe, expect, it } from 'vitest';
import { missingFor, phoneLevel, turnsOffWith, withSwitch } from './switchRules';

const all = {
  canSend: true,
  canAnswer: true,
  canUseFullAccess: true,
  canUseTerminal: true,
  canStartStop: true,
};
const viewOnly = {
  canSend: false,
  canAnswer: false,
  canUseFullAccess: false,
  canUseTerminal: false,
  canStartStop: false,
};
const noTerminal = { ...all, canUseTerminal: false };

describe('a phone’s switches, each over the one before', () => {
  it('names what a switch still needs, from the bottom up', () => {
    expect(missingFor(viewOnly, 'canSend')).toEqual([]);
    expect(missingFor(viewOnly, 'canAnswer')).toEqual(['canSend']);
    expect(missingFor(viewOnly, 'canUseFullAccess')).toEqual(['canSend', 'canAnswer']);
    expect(missingFor({ ...all, canAnswer: false }, 'canUseFullAccess')).toEqual(['canAnswer']);
  });

  it('names what goes off with a switch: only what builds on it and is on', () => {
    expect(turnsOffWith(noTerminal, 'canSend')).toEqual([
      'canAnswer',
      'canUseFullAccess',
      'canStartStop',
    ]);
    expect(
      turnsOffWith({ ...noTerminal, canUseFullAccess: false, canStartStop: false }, 'canSend'),
    ).toEqual(['canAnswer']);
    expect(turnsOffWith(noTerminal, 'canAnswer')).toEqual(['canUseFullAccess']);
    expect(turnsOffWith(noTerminal, 'canUseFullAccess')).toEqual([]);
    expect(turnsOffWith(all, 'canStartStop')).toEqual([]);
  });

  it('turns off what builds on a switch turned off, as the daemon does', () => {
    expect(withSwitch(all, 'canSend', false)).toEqual(viewOnly);
    expect(withSwitch(all, 'canAnswer', false)).toEqual({
      ...viewOnly,
      canSend: true,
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

  it('puts the terminal over full access, which goes off with it', () => {
    expect(missingFor(viewOnly, 'canUseTerminal')).toEqual([
      'canSend',
      'canAnswer',
      'canUseFullAccess',
    ]);
    expect(missingFor({ ...noTerminal, canUseFullAccess: false }, 'canUseTerminal')).toEqual([
      'canUseFullAccess',
    ]);
    expect(missingFor(noTerminal, 'canUseTerminal')).toEqual([]);
    expect(turnsOffWith(all, 'canUseFullAccess')).toEqual(['canUseTerminal']);
    expect(turnsOffWith(all, 'canAnswer')).toEqual(['canUseFullAccess', 'canUseTerminal']);
    expect(turnsOffWith(all, 'canSend')).toEqual([
      'canAnswer',
      'canUseFullAccess',
      'canUseTerminal',
      'canStartStop',
    ]);
    expect(turnsOffWith(all, 'canUseTerminal')).toEqual([]);
    expect(withSwitch(all, 'canUseFullAccess', false)).toEqual({
      ...all,
      canUseFullAccess: false,
      canUseTerminal: false,
    });
    expect(withSwitch({ ...noTerminal, canUseFullAccess: false }, 'canUseTerminal', true)).toEqual({
      ...noTerminal,
      canUseFullAccess: false,
    });
  });

  it('says in a word how much a phone may do', () => {
    expect(phoneLevel(viewOnly)).toBe('viewOnly');
    expect(phoneLevel({ ...viewOnly, canSend: true })).toBe('send');
    expect(phoneLevel({ ...noTerminal, canUseFullAccess: false })).toBe('sendAndAnswer');
    expect(phoneLevel(noTerminal)).toBe('fullAccess');
    expect(phoneLevel(all)).toBe('terminal');
  });
});
