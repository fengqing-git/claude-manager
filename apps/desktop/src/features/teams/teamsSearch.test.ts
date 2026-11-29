import { describe, expect, it } from 'vitest';
import { parseTeamsSearch } from './teamsSearch';

describe('the 協作 page’s address', () => {
  it('opens 對話 by default, and the three modes by name', () => {
    expect(parseTeamsSearch({})).toEqual({ tab: 'chat' });
    expect(parseTeamsSearch({ tab: 'lineup' })).toEqual({ tab: 'lineup' });
    expect(parseTeamsSearch({ tab: 'tasks', view: 'map' })).toEqual({ tab: 'tasks', view: 'map' });
    // A view belongs to 任務 only.
    expect(parseTeamsSearch({ tab: 'chat', view: 'map' })).toEqual({ tab: 'chat' });
  });

  it('opens the team file, a member and a task as sheets over any mode', () => {
    expect(parseTeamsSearch({ tab: 'lineup', file: 'checks' })).toEqual({
      tab: 'lineup',
      file: 'checks',
    });
    expect(parseTeamsSearch({ tab: 'chat', who: 'agent:a1cx', job: 'tcd01' })).toEqual({
      tab: 'chat',
      who: 'agent:a1cx',
      job: 'tcd01',
    });
    expect(parseTeamsSearch({ file: 'secrets' })).toEqual({ tab: 'chat' });
  });

  it('takes every address from before v3 to where it meant', () => {
    // A task alone opened over the board.
    expect(parseTeamsSearch({ job: 'tcd01' })).toEqual({ tab: 'tasks', job: 'tcd01' });
    expect(parseTeamsSearch({ tab: 'board' })).toEqual({ tab: 'tasks', view: 'board' });
    expect(parseTeamsSearch({ tab: 'map' })).toEqual({ tab: 'tasks', view: 'map' });
    expect(parseTeamsSearch({ tab: 'tasks', job: 'tcd01' })).toEqual({
      tab: 'tasks',
      job: 'tcd01',
    });
    // Settings became 陣容, and three of its sections the team file.
    expect(parseTeamsSearch({ tab: 'settings' })).toEqual({ tab: 'lineup' });
    expect(parseTeamsSearch({ tab: 'settings', section: 'roles', role: 'lead' })).toEqual({
      tab: 'lineup',
      section: 'roles',
      role: 'lead',
    });
    expect(parseTeamsSearch({ tab: 'settings', section: 'rules' }).file).toBe('rules');
    expect(parseTeamsSearch({ tab: 'settings', section: 'memory' }).file).toBe('memory');
    expect(parseTeamsSearch({ tab: 'settings', section: 'projects' }).file).toBe('folders');
    // A member's page became its live view over 對話; the members' list became 陣容.
    expect(parseTeamsSearch({ tab: 'members', who: 'agent:a1cx' })).toEqual({
      tab: 'chat',
      who: 'agent:a1cx',
    });
    expect(parseTeamsSearch({ tab: 'members' })).toEqual({ tab: 'lineup' });
    expect(parseTeamsSearch({ tab: 'collaborators' })).toEqual({ tab: 'lineup' });
    expect(parseTeamsSearch({ who: 'agent:a1cx' })).toEqual({ tab: 'chat', who: 'agent:a1cx' });
  });

  it('keeps only ids it can trust', () => {
    const search = parseTeamsSearch({
      team: 'g1cmdv',
      goal: '<script>',
      job: '../x',
      who: 'account:bad',
      section: 'memory',
      role: 'r7sec1',
      conversation: '0192F7A0-0006-7000-8000-00000000A001',
    });
    expect(search).toEqual({
      tab: 'chat',
      team: 'g1cmdv',
      section: 'memory',
      role: 'r7sec1',
      conversation: '0192f7a0-0006-7000-8000-00000000a001',
    });
  });
});
