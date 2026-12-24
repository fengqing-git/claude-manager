import { describe, expect, it } from 'vitest';
import { leadSlashOf } from './leadSlash';

describe('what a slash command typed to 駕駛員 does', () => {
  it.each([
    ['/usage', 'panel'],
    ['/usage x', 'panel'],
    ['/Usage\nx', 'panel'],
    ['/cost x', 'panel'],
    ['/context why so full', 'panel'],
    ['/mcp', 'panel'],
    ['/mcp reconnect docs', 'send'],
    ['/model', 'terminal'],
    ['/model opus', 'send'],
    ['/config', 'terminal'],
    ['/compact keep the plan', 'send'],
    ['/usage-report x', 'send'],
    ['go on', 'send'],
  ])('%s: %s', (typed, does) => {
    expect(leadSlashOf(typed)).toBe(does);
  });
});
