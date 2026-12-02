import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { ToolChild } from '../chatModel';
import { pastTeamTitle, pastTeamTool } from './pastTeam';

const t = i18n.getFixedT('zh-TW');
const call = (tool: string, input: unknown = {}): ToolChild => ({
  id: 'a',
  tool,
  input,
  state: 'done',
  output: '',
});

describe('a call of the collaboration before crews', () => {
  it('is known however its conversation reached it', () => {
    expect(pastTeamTool('mcp__team__delegate')).toBe('delegate');
    expect(pastTeamTool('mcp__plugin_cm-desktop_team__wait')).toBe('wait');
    expect(pastTeamTool('mcp__crew__start')).toBeNull();
    expect(pastTeamTool('mcp__teams__x')).toBeNull();
  });

  it('reads in plain words, never by its tool’s name or a task’s number', () => {
    const title = (tool: string, input?: unknown) =>
      pastTeamTitle(call(`mcp__team__${tool}`, input), t);
    expect(title('delegate', { account: 'Lucky', title: '登入頁' })).toBe('把「登入頁」交給 Lucky');
    expect(title('delegate', 'broken')).toBe('安排了協作');
    expect(title('create_tasks', { tasks: [{}, {}] })).toBe('建立了 2 個任務');
    expect(title('wait', { job: 't7k2a' })).toBe('等任務回報');
    expect(title('get_task', { job: 'T-0012' })).toBe('看了任務');
    expect(title('accept', { job: 'T-0012' })).toBe('安排了協作');
  });
});
