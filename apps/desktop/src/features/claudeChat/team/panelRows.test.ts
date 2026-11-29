import { describe, expect, it } from 'vitest';
import type { TeamJob } from '@/ipc/types';
import { applyBridgeMessage, type ChatState, INITIAL_CHAT } from '../chatModel';
import type { BackgroundTask } from '../tasks/taskModel';
import { panelRows, runningCount } from './panelRows';
import { clearRefs, noteDelegation, refsFromSaved, type TeamRef } from './teamRefs';

function job(id: string, state: TeamJob['state'], minute: number): TeamJob {
  const at = (offset: number) => new Date(Date.UTC(2026, 10, 13, 8, minute + offset)).toISOString();
  return {
    id,
    leader: 'leader',
    number: 1,
    priority: 'normal',
    rank: 0,
    folder: '/Users/me/app',
    helper: 'helper',
    helperName: 'Lucky',
    title: id,
    state,
    branch: `cm/lucky/${id}`,
    worktree: '/repo',
    createdAt: at(0),
    updatedAt: at(5),
  };
}

function ref(id: string, isCleared = false): TeamRef {
  return { id: `call-${id}`, job: id, input: { account: 'Lucky' }, isCleared };
}

function task(id: string, state: BackgroundTask['state'], startedAt: number): BackgroundTask {
  return {
    id,
    kind: 'agent',
    title: id,
    detail: '',
    command: '',
    state,
    isBackground: true,
    startedAt,
    endedAt: state === 'running' ? null : startedAt + 60_000,
    cliId: id,
    steps: [],
    summary: '',
    result: '',
    isHandedBack: false,
    isCleared: false,
    model: null,
    effort: null,
    branch: null,
  };
}

const minute = (value: number) => Date.UTC(2026, 10, 13, 8, value);

describe('the background tasks panel with tasks for other accounts', () => {
  it('sorts them in among the rest, with paused ones apart', () => {
    const jobs = [
      job('twork', 'working', 2),
      job('tpaus', 'paused', 1),
      job('tdone', 'done', 0),
      job('tgone', 'cancelled', 3),
      job('tstrt', 'starting', 6),
    ];
    const refs = [ref('tdone'), ref('tpaus'), ref('twork'), ref('tgone', true), ref('tstrt')];
    const tasks = [task('agent-run', 'running', minute(4)), task('agent-done', 'done', minute(1))];
    const rows = panelRows(tasks, refs, jobs);
    const ids = (list: typeof rows.running) => list.map((row) => row.id);
    expect(ids(rows.running)).toEqual(['call-twork', 'agent-run', 'call-tstrt']);
    expect(ids(rows.paused)).toEqual(['call-tpaus']);
    // Ended latest first: the task for Lucky at 8:05, the subagent at 8:02.
    expect(ids(rows.finished)).toEqual(['call-tdone', 'agent-done']);
  });

  it('counts helpers at work on the button, but not a paused task', () => {
    const jobs = [
      job('twork', 'working', 0),
      job('tpaus', 'paused', 0),
      job('tpsng', 'pausing', 0),
    ];
    const refs = [ref('twork'), ref('tpaus'), ref('tpsng')];
    expect(runningCount([task('a', 'running', 0)], refs, jobs)).toBe(3);
    expect(runningCount([], refs, undefined)).toBe(0);
  });

  it('leaves out a task the daemon no longer lists', () => {
    expect(panelRows([], [ref('tgone')], [job('tother', 'working', 0)]).running).toEqual([]);
  });
});

describe('the tasks a conversation handed over', () => {
  const call = { id: 'call', tool: 'mcp__team__delegate', input: { account: 'Lucky' } };

  it('are remembered once their answer names a task, once each', () => {
    const once = noteDelegation([], call, '{"job":"t7k2a"}');
    expect(once).toEqual([{ id: 'call', job: 't7k2a', input: call.input, isCleared: false }]);
    expect(noteDelegation(once, { ...call, id: 'again' }, '{"job":"t7k2a"}')).toBe(once);
    expect(noteDelegation([], call, '{"error":"no"}')).toEqual([]);
    expect(noteDelegation([], { ...call, tool: 'Bash' }, '{"job":"t7k2a"}')).toEqual([]);
  });

  it('come from the calls of a saved conversation, and clear like finished tasks', () => {
    const refs = refsFromSaved([
      {
        kind: 'tool',
        id: 'a',
        tool: call.tool,
        input: {},
        state: 'done',
        output: '{"job":"taaaa"}',
      },
      {
        kind: 'tool',
        id: 'b',
        tool: call.tool,
        input: {},
        state: 'error',
        output: '{"job":"tbbbb"}',
      },
    ]);
    expect(refs.map((entry) => entry.job)).toEqual(['taaaa']);
    expect(clearRefs(refs, ['taaaa'])[0]?.isCleared).toBe(true);
  });

  it('outlive /clear, as running tasks do', () => {
    let chat: ChatState = { ...INITIAL_CHAT, phase: 'active' };
    const event = (value: unknown) => {
      chat = applyBridgeMessage(chat, { type: 'event', event: value } as never);
    };
    event({ kind: 'tool_start', id: 'd', tool: call.tool, input: call.input, agent: null });
    event({
      kind: 'tool_end',
      id: 'd',
      isError: false,
      text: '{"job":"t7k2a"}',
      agent: null,
      task: null,
    });
    expect(chat.teamJobs.map((entry) => entry.job)).toEqual(['t7k2a']);
    event({ kind: 'command_output', name: 'clear', args: '', text: '' });
    expect(chat.items).toEqual([]);
    expect(chat.teamJobs.map((entry) => entry.job)).toEqual(['t7k2a']);
  });

  it('include those a subagent handed over, though its calls are not the conversation’s rows', () => {
    let chat: ChatState = { ...INITIAL_CHAT, phase: 'active' };
    const event = (value: unknown) => {
      chat = applyBridgeMessage(chat, { type: 'event', event: value } as never);
    };
    event({ kind: 'tool_start', id: 'agent', tool: 'Agent', input: {}, agent: null });
    event({
      kind: 'agent_start',
      tool: 'agent',
      agent: 'a1',
      description: 'Hand it over',
      type: 'general-purpose',
      isBackground: false,
    });
    event({ kind: 'tool_start', id: 'd', tool: call.tool, input: call.input, agent: 'a1' });
    event({
      kind: 'tool_end',
      id: 'd',
      isError: false,
      text: '{"job":"t7k2a"}',
      agent: 'a1',
      task: null,
      worktree: null,
    });
    event({ kind: 'tool_start', id: 'e', tool: call.tool, input: call.input, agent: 'a1' });
    event({
      kind: 'tool_end',
      id: 'e',
      isError: true,
      text: '{"job":"tbbbb"}',
      agent: 'a1',
      task: null,
      worktree: null,
    });
    expect(chat.teamJobs).toEqual([{ id: 'd', job: 't7k2a', input: call.input, isCleared: false }]);
    expect(chat.items.some((item) => item.id === 'd')).toBe(false);
  });
});
