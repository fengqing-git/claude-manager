import { describe, expect, it } from 'vitest';
import { parseCrewSearch } from './crewSearch';
import { nextCrewSearch } from './useCrewNav';

describe('the 協作 page’s address', () => {
  it('reads its own words and drops what is not an id', () => {
    expect(
      parseCrewSearch({ project: 'g1cmdv', tab: 'chat', goal: 'o1', task: 't00002', at: 'middle' }),
    ).toEqual({ project: 'g1cmdv', tab: 'chat', goal: 'o1', task: 't00002', at: 'middle' });
    expect(parseCrewSearch({ project: '../x', task: 'A B', tab: 'nope' })).toEqual({ tab: 'chat' });
  });

  it('opens the older addresses where they meant', () => {
    expect(parseCrewSearch({ team: 'g1cmdv', job: 'a7k2', tab: 'board' })).toEqual({
      project: 'g1cmdv',
      tab: 'chat',
      task: 'a7k2',
    });
    expect(parseCrewSearch({ team: 'g1cmdv', tab: 'members' }).tab).toBe('lineup');
    expect(parseCrewSearch({ team: 'g1cmdv', tab: 'members', job: 'a7k2' }).tab).toBe('chat');
    expect(parseCrewSearch({ terminal: 'o1' }).goal).toBe('o1');
  });

  it('keeps the open task while 陣容 shows', () => {
    const search = { tab: 'lineup', task: 't00001' };
    expect(parseCrewSearch(search)).toEqual(search);
  });

  it('opens another task at the side unless it says otherwise', () => {
    const middle = { tab: 'chat', task: 't00001', at: 'middle' };
    expect(nextCrewSearch(middle, { task: 't00002' })).toEqual({ tab: 'chat', task: 't00002' });
    expect(nextCrewSearch(middle, { goal: 'o2' })).toEqual({
      tab: 'chat',
      goal: 'o2',
      task: 't00001',
      at: 'middle',
    });
    expect(nextCrewSearch(middle, { task: undefined })).toEqual({ tab: 'chat' });
  });
});
