import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { groupRows } from '../ChatTranscript';
import type { ToolItem } from '../chatModel';
import { stepsSummary } from './TeamSteps';
import { delegateInput, isDelegateTool, teamStepTitle, teamToolOf } from './teamTools';

const t = i18n.getFixedT('zh-TW');
const en = i18n.getFixedT('en');
const enList = (names: readonly string[]) => names.join(', ');

function call(tool: string, input: unknown, id = tool): ToolItem {
  return { kind: 'tool', id, tool, input, state: 'done', output: '' };
}

describe('team tools', () => {
  it('are told apart from other MCP tools by their server', () => {
    expect(teamToolOf('mcp__team__delegate')).toBe('delegate');
    expect(teamToolOf('mcp__team__wait')).toBe('wait');
    expect(teamToolOf('mcp__team__shutdown')).toBeNull();
    expect(teamToolOf('mcp__teams__wait')).toBeNull();
    expect(teamToolOf('Bash')).toBeNull();
  });

  it('are the same tools in a conversation from 桌面版, where its plugin names the server', () => {
    expect(teamToolOf('mcp__plugin_cm-desktop_team__delegate')).toBe('delegate');
    expect(teamToolOf('mcp__plugin_cm-desktop_team__create_tasks')).toBe('create_tasks');
    expect(teamToolOf('mcp__plugin_cm-desktop_team__shutdown')).toBeNull();
    expect(teamToolOf('mcp__plugin_cm-desktop_ssh__run')).toBeNull();
    expect(teamToolOf('mcp__plugin_other_team__delegate')).toBeNull();
    expect(isDelegateTool('mcp__team__delegate')).toBe(true);
    expect(isDelegateTool('mcp__plugin_cm-desktop_team__delegate')).toBe(true);
    expect(isDelegateTool('mcp__plugin_cm-desktop_team__wait')).toBe(false);
    expect(
      teamStepTitle(
        call('mcp__plugin_cm-desktop_team__delegate', { account: 'Lucky', title: '寫測試' }),
        true,
        t,
      ),
    ).toBe(
      teamStepTitle(call('mcp__team__delegate', { account: 'Lucky', title: '寫測試' }), true, t),
    );
  });

  it('read what the leader asked for, whatever else the input holds', () => {
    expect(
      delegateInput({ account: ' Lucky ', title: '修正登入', task: '細節', effort: 'high', x: 1 }),
    ).toEqual({ account: 'Lucky', title: '修正登入', task: '細節', model: null, effort: 'high' });
    expect(delegateInput('nonsense')).toEqual({
      account: '',
      title: '',
      task: '',
      model: null,
      effort: null,
    });
  });

  it('name the task by its title, never by its number', () => {
    const known = (job: string) => (job === 't7k2a' ? { title: '修正「登入」' } : null);
    const list = (names: readonly string[]) => names.join('、');
    expect(
      teamStepTitle(call('mcp__team__wait', { jobs: ['t7k2a'] }), true, t, { known, list }),
    ).toBe('正在等待「修正『登入』」');
    expect(teamStepTitle(call('mcp__team__wait', {}), true, t)).toBe('正在等待進行中的任務');
    // A title inside 「」 turns its own corner quotes into 『』.
    expect(teamStepTitle(call('mcp__team__pause', { job: 't7k2a' }), false, t, { known })).toBe(
      '暫停「修正『登入』」',
    );
    // A task the list no longer has is 「一個任務」, or the title its answer gave.
    expect(teamStepTitle(call('mcp__team__cancel', { job: 'T-0099' }), false, t)).toBe(
      '取消一個任務',
    );
    expect(
      teamStepTitle(
        {
          ...call('mcp__team__cancel', { job: 'T-0099' }),
          output: JSON.stringify({
            id: 'T-0099',
            job: 't9x1z',
            title: '舊報表',
            state: 'cancelled',
          }),
        },
        false,
        t,
      ),
    ).toBe('取消「舊報表」');
    expect(
      teamStepTitle(call('mcp__team__wait', { jobs: ['T-0001', 'T-0002', 'T-0003'] }), true, t),
    ).toBe('正在等待 3 個任務');
    expect(
      teamStepTitle(call('mcp__team__delegate', { account: 'Lucky', title: '寫測試' }), true, t),
    ).toBe('正在把「寫測試」交給 Lucky');
  });

  it('say what a wait came back with, who is asked included', () => {
    const output = JSON.stringify({
      jobs: [
        { id: 'T-0012', job: 't7k2a', title: 'A', state: 'review', priority: 'normal' },
        { id: 'T-0013', job: 't7k2b', title: 'B', state: 'working', priority: 'normal' },
        {
          id: 'T-0014',
          job: 't7k2c',
          title: 'C',
          state: 'waiting_answer',
          priority: 'high',
          question: { to: 'owner', kind: 'decision', question: '?' },
        },
      ],
      helperMessages: [{ id: 'T-0013', job: 't7k2b', helper: 'Lucky', text: 'hi' }],
    });
    const wait = { ...call('mcp__team__wait', { jobs: ['T-0012', 'T-0013', 'T-0014'] }), output };
    const known = (job: string) =>
      ({ 'T-0012': { title: 'A' }, 'T-0013': { title: 'B' } })[job] ?? null;
    expect(teamStepTitle(wait, false, t, { known })).toBe(
      '等待「A」、「B」等 3 個任務：「A」待驗收、「C」等你回答、收到 1 則訊息',
    );
    const still = { ...wait, output: JSON.stringify({ jobs: [] }) };
    expect(teamStepTitle(still, false, t, { known })).toBe(
      '等待「A」、「B」等 3 個任務，還沒有結果',
    );
    expect(teamStepTitle(wait, false, en, { known, list: enList })).toBe(
      'Waited for “A”, “B” and 3 more: “A” (Awaiting review), “C” (Needs your answer), 1 message',
    );
  });

  it('count what the user told a helper apart from what the helpers wrote', () => {
    const output = JSON.stringify({
      jobs: [],
      helperMessages: [{ id: 'T-0013', job: 't7k2b', helper: 'Lucky', text: 'hi' }],
      userMessages: [
        { id: 'T-0013', job: 't7k2b', helper: 'Lucky', text: 'use pnpm' },
        { id: 'T-0013', job: 't7k2b', helper: 'Lucky', text: 'and vitest' },
      ],
    });
    expect(teamStepTitle({ ...call('mcp__team__wait', {}), output }, false, t)).toBe(
      '等待結束：收到 1 則訊息、轉達你的 2 則訊息',
    );
  });

  it('say a repeated call once, with how often it came', () => {
    expect(stepsSummary(['等待「A」', '等待「A」', '暫停「B」'], t)).toBe(
      '等待「A」（2 次）、暫停「B」',
    );
  });
});

describe('team calls in the conversation', () => {
  it('give each handed-over task its own card and let the other calls share a line', () => {
    const rows = groupRows(
      [
        call('Read', { file_path: 'a.ts' }, 'read'),
        call('mcp__team__helpers', {}, 'helpers'),
        call('mcp__team__delegate', { account: 'Lucky' }, 'one'),
        call('mcp__team__delegate', { account: 'Demo' }, 'two'),
        call('mcp__team__wait', {}, 'wait-1'),
        call('mcp__team__wait', {}, 'wait-2'),
        { kind: 'assistant', id: 'answer', text: '兩邊都做完了。' },
      ],
      true,
    );
    expect(rows.map((row) => row.kind)).toEqual([
      'tools',
      'teamSteps',
      'teamTask',
      'teamTask',
      'teamSteps',
      'assistant',
    ]);
    const waits = rows[4];
    expect(waits?.kind === 'teamSteps' && waits.tools.map((tool) => tool.id)).toEqual([
      'wait-1',
      'wait-2',
    ]);
  });
});

describe('work-order tools', () => {
  it('draw a bulk creation as a card and the rest as steps with the task named', () => {
    const rows = groupRows(
      [
        call('mcp__team__create_tasks', { tasks: [{ title: 'A' }, { title: 'B' }] }, 'c1'),
        call('mcp__team__send_back', { job: 'T-0012', feedback: 'focus' }, 's1'),
        call('mcp__team__accept', { job: 'T-0013' }, 'a1'),
      ],
      true,
    );
    expect(rows.map((row) => row.kind)).toEqual(['teamTask', 'teamSteps']);
    expect(teamStepTitle(call('mcp__team__send_back', { job: 'T-0012' }), false, t)).toBe(
      '把一個任務送回修改',
    );
    const sent = {
      ...call('mcp__team__send_back', { job: 'T-0012' }),
      output: JSON.stringify({
        id: 'T-0012',
        job: 't7k2a',
        title: 'A',
        state: 'changes_requested',
        priority: 'high',
        round: 1,
      }),
    };
    expect(teamStepTitle(sent, false, t)).toBe('把「A」送回修改，進入第 2 輪');
    expect(
      teamStepTitle(call('mcp__team__accept', { job: 't1' }), true, t, {
        known: () => ({ title: '修正登入' }),
      }),
    ).toBe('正在驗收「修正登入」');
    expect(
      teamStepTitle(call('mcp__team__accept', { job: 't1' }), false, t, {
        known: () => ({ title: '修正登入' }),
      }),
    ).toBe('「修正登入」驗收通過');
    expect(teamStepTitle(call('mcp__team__create_tasks', { tasks: [{}, {}, {}] }), false, t)).toBe(
      '建立了 3 個任務',
    );
    // No space is left beside full-width punctuation.
    expect(
      teamStepTitle(
        call('mcp__team__move_task', { job: 't1', priority: 'high', before: 'T-0036' }),
        false,
        t,
        { known: (job) => ({ t1: { title: '報表' }, 'T-0036': { title: '首頁' } })[job] ?? null },
      ),
    ).toBe('把「報表」調到「高」，排在「首頁」前面');
    expect(
      teamStepTitle(
        call('mcp__team__update_task', { job: 'T-0012', title: 'x', priority: 'low' }),
        false,
        t,
        { known: () => ({ title: '報表' }) },
      ),
    ).toBe('修改「報表」的標題、優先順序');
    expect(teamStepTitle(call('mcp__team__factory', {}), false, t)).toBe('查看派工狀態');
  });
});

describe('trying again and accepting several', () => {
  const titles: Record<string, string> = { t7k2a: '登入頁', t7k2b: '報表', t7k2c: '首頁' };
  const known = (job: string) => (titles[job] ? { title: titles[job] } : null);
  const list = (names: readonly string[]) => names.join('、');

  it('are team tools with their own words, in every language', () => {
    expect(teamToolOf('mcp__team__retry')).toBe('retry');
    expect(teamToolOf('mcp__plugin_cm-desktop_team__retry')).toBe('retry');
    const retry = call('mcp__team__retry', { job: 't7k2a' });
    const answered = {
      ...retry,
      output: JSON.stringify({
        id: 'T-0012',
        job: 't7k2a',
        title: '登入頁',
        state: 'queued',
        helper: 'Lucky',
        next: 'It goes back to Lucky…',
      }),
    };
    const words = {
      'zh-TW': ['正在讓「登入頁」再試一次', '請 Lucky 再試一次「登入頁」'],
      'zh-CN': ['正在让“登入頁”再试一次', '请 Lucky 再试一次“登入頁”'],
      ja: [
        '「登入頁」をもう一度試してもらっています',
        'Lucky に「登入頁」をもう一度試してもらいました',
      ],
      en: ['Trying “登入頁” again', 'Asked Lucky to try “登入頁” again'],
    } as const;
    for (const [language, [live, done]] of Object.entries(words)) {
      const fixed = i18n.getFixedT(language);
      expect(teamStepTitle(retry, true, fixed, { known }), language).toBe(live);
      expect(teamStepTitle(answered, false, fixed, { known }), language).toBe(done);
    }
    expect(teamStepTitle(retry, false, t, { known })).toBe('讓「登入頁」再試一次');
  });

  it('name the tasks of an accept of several, and say how many did not pass', () => {
    const accept = call('mcp__team__accept', { jobs: ['t7k2a', 't7k2b', 't7k2c', 'T-0099'] });
    expect(teamStepTitle(accept, true, t, { known, list })).toBe(
      '正在驗收「登入頁」、「報表」、「首頁」等 4 個任務',
    );
    const all = {
      ...accept,
      output: JSON.stringify({
        results: [
          { id: 'T-0012', job: 't7k2a', title: '登入頁', state: 'done', accepted: true },
          { id: 'T-0013', job: 't7k2b', title: '報表', state: 'done', accepted: true },
        ],
        accepted: 2,
        refused: 0,
      }),
    };
    expect(teamStepTitle(all, false, t, { known, list })).toBe('「登入頁」、「報表」驗收通過');
    expect(teamStepTitle(all, false, en, { known, list: enList })).toBe(
      'Accepted “登入頁”, “報表”',
    );
    const some = {
      ...accept,
      output: JSON.stringify({
        results: [
          { id: 'T-0012', job: 't7k2a', title: '登入頁', state: 'done', accepted: true },
          { job: 't7k2b', accepted: false, error: 'cannot accept a task that is working' },
        ],
        accepted: 1,
        refused: 1,
      }),
    };
    expect(teamStepTitle(some, false, t, { known, list })).toBe(
      '驗收「登入頁」、「報表」：1 個通過，1 個沒有通過',
    );
    expect(teamStepTitle(some, false, en, { known, list: enList })).toBe(
      'Reviewed “登入頁”, “報表”: 1 accepted, 1 not accepted',
    );
    // One task named the old way still reads as before.
    expect(teamStepTitle(call('mcp__team__accept', { job: 't7k2a' }), true, t, { known })).toBe(
      '正在驗收「登入頁」',
    );
  });
});
