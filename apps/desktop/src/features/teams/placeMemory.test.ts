import { afterEach, describe, expect, it } from 'vitest';
import { placeOf, rememberPlace } from './placeMemory';

afterEach(() => localStorage.clear());

describe('where the person left each team', () => {
  it('keeps each team’s mode, task view and goal apart', () => {
    rememberPlace('g1', { tab: 'lineup' });
    rememberPlace('g2', { tab: 'tasks', view: 'map' });
    rememberPlace('g1', { goal: 'o1role' });
    expect(placeOf('g1')).toEqual({ tab: 'lineup', goal: 'o1role' });
    expect(placeOf('g2')).toEqual({ tab: 'tasks', view: 'map' });
    expect(placeOf('g3')).toBeUndefined();
  });

  it('drops what does not read as a place, and survives a broken store', () => {
    localStorage.setItem(
      'cm:teams-place',
      JSON.stringify({ g1: { tab: 'settings', view: 'list', goal: '../x' }, g2: 'chat' }),
    );
    expect(placeOf('g1')).toEqual({});
    expect(placeOf('g2')).toBeUndefined();
    localStorage.setItem('cm:teams-place', '{not json');
    expect(placeOf('g1')).toBeUndefined();
    rememberPlace('g1', { tab: 'chat' });
    expect(placeOf('g1')).toEqual({ tab: 'chat' });
  });

  it('forgets the teams looked at longest ago past fifty', () => {
    for (let index = 0; index < 52; index += 1) rememberPlace(`g${index}`, { tab: 'chat' });
    expect(placeOf('g0')).toBeUndefined();
    expect(placeOf('g1')).toBeUndefined();
    expect(placeOf('g51')).toEqual({ tab: 'chat' });
  });
});
