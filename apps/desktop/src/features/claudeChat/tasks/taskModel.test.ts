import { describe, expect, it } from 'vitest';
import {
  addStep,
  type BackgroundTask,
  clearFinished,
  endAgent,
  endCall,
  endTask,
  exitOf,
  keepRunning,
  matchInFlight,
  plainOutput,
  revealTasks,
  setAgentRun,
  setBranch,
  setOutput,
  settleForeground,
  startAgent,
  startCall,
  taskDuration,
  taskKindOf,
  tasksFromSaved,
} from './taskModel';

const shell = (id = 'call', cliId: string | null = 'shell-1'): BackgroundTask => {
  const started = startCall(
    [],
    id,
    'shell',
    'Bash',
    { command: 'make\nmore', description: 'Build', run_in_background: true },
    1000,
  );
  return { ...(started[0] as BackgroundTask), cliId };
};

const end = (over: Partial<Parameters<typeof endTask>[1]> = {}) => ({
  task: 'shell-1',
  tool: null,
  status: 'completed',
  summary: '',
  result: '',
  ...over,
});

describe('taskKindOf', () => {
  it('knows calls that start something on the side', () => {
    expect(taskKindOf('Agent', {})).toBe('agent');
    expect(taskKindOf('Task', {})).toBe('agent');
    expect(taskKindOf('Monitor', {})).toBe('monitor');
    expect(taskKindOf('Workflow', {})).toBe('workflow');
    expect(taskKindOf('Bash', { run_in_background: true })).toBe('shell');
  });

  it('leaves plain calls alone, including a command that only might go there', () => {
    expect(taskKindOf('Bash', { command: 'ls' })).toBeNull();
    expect(taskKindOf('Bash', { run_in_background: 'true' })).toBeNull();
    expect(taskKindOf('Read', {})).toBeNull();
  });
});

describe('starting and ending', () => {
  it('names a command by its description, or else its first line', () => {
    expect(shell().title).toBe('Build');
    const [bare] = startCall([], 'x', 'shell', 'Bash', { command: 'make\nmore' }, 0);
    expect(bare?.title).toBe('make');
    expect(bare?.command).toBe('make\nmore');
  });

  it('does not count the same call twice', () => {
    const tasks = [shell()];
    expect(startCall(tasks, 'call', 'shell', 'Bash', {}, 2000)).toBe(tasks);
  });

  it('takes a launch as a start, not an end', () => {
    const [task] = endCall(
      [shell('call', null)],
      'call',
      null,
      { isError: false, text: 'running', launched: { id: 'shell-1', name: '' } },
      2000,
    );
    expect(task).toMatchObject({ state: 'running', cliId: 'shell-1', result: '', endedAt: null });
  });

  it('ends a command that never went to the background with what it printed', () => {
    const [task] = endCall(
      [shell('call', null)],
      'call',
      null,
      { isError: false, text: 'done quickly', launched: null },
      2000,
    );
    expect(task).toMatchObject({ state: 'done', result: 'done quickly', endedAt: 2000 });
  });

  it('marks a call refused outright as failed, even a background subagent', () => {
    const started = startAgent(
      startCall([], 'a', 'agent', 'Agent', { run_in_background: true }, 0),
      { tool: 'a', agent: 'x', description: 'Look', type: 'Explore', isBackground: true },
      0,
    );
    const [task] = endCall(started, 'a', null, { isError: true, text: 'no', launched: null }, 5);
    expect(task).toMatchObject({ state: 'failed', result: 'no' });
  });

  it('leaves a background subagent running when its call returns', () => {
    const started = startAgent(
      startCall([], 'a', 'agent', 'Agent', {}, 0),
      { tool: 'a', agent: 'x', description: 'Look', type: 'Explore', isBackground: true },
      0,
    );
    const [task] = endCall(started, 'a', null, { isError: false, text: 'ok', launched: null }, 5);
    expect(task).toMatchObject({ state: 'running', title: 'Look', detail: 'Explore' });
  });

  it('gives each of a workflow’s agents a row, though all name the workflow’s call', () => {
    const workflow = startCall([], 'w', 'workflow', 'Workflow', { description: 'Review' }, 0);
    const spawned = (agent: string) => ({
      tool: 'w',
      agent,
      description: agent,
      type: 'general-purpose',
      isBackground: true,
    });
    const tasks = startAgent(startAgent(workflow, spawned('one'), 0), spawned('two'), 0);
    expect(tasks.map((task) => task.id)).toEqual(['w', 'agent-one', 'agent-two']);
    expect(tasks[0]?.cliId).toBeNull();
  });

  it('takes a resumed agent up again in its old row', () => {
    const first = startAgent(
      [],
      { tool: null, agent: 'x', description: 'Look', type: '', isBackground: true },
      0,
    );
    const over = endAgent(first, { agent: 'x', reason: 'answer', answer: 'Done' }, 5);
    const again = startAgent(
      over,
      { tool: 's', agent: 'x', description: '', type: '', isBackground: true },
      9,
    );
    expect(again).toHaveLength(1);
    expect(again[0]).toMatchObject({ state: 'running', endedAt: null, title: 'Look' });
    const cleared = clearFinished(over);
    const back = startAgent(
      cleared,
      { tool: 's', agent: 'x', description: '', type: '', isBackground: true },
      9,
    );
    expect(back[0]?.isCleared).toBe(false);
  });

  it('reads how a subagent’s turn ended', () => {
    const agent = (reason: string) =>
      endAgent(
        startAgent(
          [],
          { tool: null, agent: 'x', description: '', type: '', isBackground: true },
          0,
        ),
        { agent: 'x', reason, answer: '' },
        1,
      )[0]?.state;
    expect(agent('answer')).toBe('done');
    expect(agent('aborted')).toBe('stopped');
    expect(agent('error')).toBe('failed');
    expect(agent('refusal')).toBe('failed');
  });
});

describe('what a subagent runs on', () => {
  const spawned = (agent: string, tool: string) =>
    startAgent(
      startCall([], tool, 'agent', 'Agent', {}, 0),
      { tool, agent, description: agent, type: '', isBackground: true },
      0,
    );
  const two = [...spawned('x', 'a'), ...spawned('y', 'b')];

  it('starts unknown, and takes the model and effort of the agent’s own requests', () => {
    expect(two[0]).toMatchObject({ model: null, effort: null });
    const tasks = setAgentRun(two, 'y', { model: 'claude-opus-5-5', effort: 'high' });
    expect(tasks[1]).toMatchObject({ model: 'claude-opus-5-5', effort: 'high' });
    expect(tasks[0]).toBe(two[0]);
  });

  it('shows the latest when the agent changes model on the way', () => {
    let tasks = setAgentRun(two, 'x', { model: 'claude-sonnet-5-5', effort: 'medium' });
    tasks = setAgentRun(tasks, 'x', { model: 'claude-haiku-5-5', effort: null });
    expect(tasks[0]).toMatchObject({ model: 'claude-haiku-5-5', effort: null });
  });

  it('changes nothing for an agent it does not know, or for news that is not new', () => {
    expect(setAgentRun(two, 'nobody', { model: 'claude-opus-5-5', effort: 'max' })).toBe(two);
    const once = setAgentRun(two, 'x', { model: 'claude-opus-5-5', effort: 'max' });
    expect(setAgentRun(once, 'x', { model: 'claude-opus-5-5', effort: 'max' })).toBe(once);
  });

  it('keeps it through the agent’s end', () => {
    const run = setAgentRun(two, 'x', { model: 'claude-opus-5-5', effort: 'max' });
    const [ended] = endAgent(run, { agent: 'x', reason: 'answer', answer: 'Done' }, 5);
    expect(ended).toMatchObject({ state: 'done', model: 'claude-opus-5-5', effort: 'max' });
  });

  it('takes a saved subagent’s model from its call, and none from a call without one', () => {
    const call = (id: string) => ({
      kind: 'tool' as const,
      id,
      tool: 'Agent',
      input: {},
      state: 'done' as const,
      output: '',
    });
    const [named, unnamed] = tasksFromSaved([
      { ...call('a'), agentRun: { model: 'claude-fable-5-1', effort: null } },
      call('b'),
    ]);
    expect(named).toMatchObject({ model: 'claude-fable-5-1', effort: null });
    expect(unnamed).toMatchObject({ model: null, effort: null });
  });
});

describe('a subagent that hands its report back', () => {
  const pointer = 'This agent’s report was delivered to you as a message from "x". Read it there.';
  const started = (isBackground: boolean) =>
    startAgent(
      startCall([], 'a', 'agent', 'Agent', { run_in_background: isBackground }, 0),
      { tool: 'a', agent: 'x', description: 'Look', type: 'Explore', isBackground },
      0,
    );
  const handback = (message: unknown) => ({
    id: 'h',
    tool: 'SubagentHandback',
    input: { message },
    state: 'done' as const,
    output: '',
  });

  it('shows the report from its hand-back call, not what points to it', () => {
    let tasks = addStep(started(true), 'x', handback('## Found it'));
    tasks = endAgent(tasks, { agent: 'x', reason: 'answer', answer: '' }, 5);
    tasks = endTask(
      tasks,
      { task: 'x', tool: 'a', status: 'completed', summary: '', result: pointer },
      6,
    );
    expect(tasks[0]).toMatchObject({ result: '## Found it', isHandedBack: true, state: 'done' });
  });

  it('falls back on its own answer, and shows nothing rather than the pointer', () => {
    const cut = addStep(started(false), 'x', handback(undefined));
    const answered = endAgent(cut, { agent: 'x', reason: 'answer', answer: 'From the answer' }, 5);
    expect(
      endCall(answered, 'a', null, { isError: false, text: pointer, launched: null }, 6)[0]?.result,
    ).toBe('From the answer');
    const silent = endAgent(cut, { agent: 'x', reason: 'answer', answer: '' }, 5);
    expect(
      endCall(silent, 'a', null, { isError: false, text: pointer, launched: null }, 6)[0]?.result,
    ).toBe('');
    expect(
      endTask(
        silent,
        { task: 'x', tool: 'a', status: 'completed', summary: '', result: pointer },
        6,
      )[0]?.result,
    ).toBe('');
  });

  it('keeps taking the notification’s result for a subagent that answered plainly', () => {
    const tasks = endTask(
      started(true),
      { task: 'x', tool: 'a', status: 'completed', summary: '', result: 'Plain' },
      6,
    );
    expect(tasks[0]?.result).toBe('Plain');
  });
});

describe('endTask', () => {
  it('reads the CLI’s status', () => {
    const state = (status: string) => endTask([shell()], end({ status }), 5)[0]?.state;
    expect(state('completed')).toBe('done');
    expect(state('failed')).toBe('failed');
    expect(state('killed')).toBe('stopped');
    expect(state('something new')).toBe('done');
  });

  it('finds a task by the call that started it when the id is unknown', () => {
    const [task] = endTask([shell('call', null)], end({ task: 'other', tool: 'call' }), 5);
    expect(task?.state).toBe('done');
  });

  it('keeps what a task left when its last word brings nothing new', () => {
    const [task] = endTask([{ ...shell(), result: 'kept' }], end(), 5);
    expect(task?.result).toBe('kept');
  });

  it('lists a task nobody announced, by how it ended', () => {
    const [task] = endTask([], end({ summary: 'Agent "x" completed' }), 5);
    expect(task).toMatchObject({ id: 'shell-1', kind: 'other', title: 'Agent "x" completed' });
    expect(task?.startedAt).toBeNull();
  });

  it('has the last say over a guess from the in-flight list', () => {
    const guessed = matchInFlight([shell()], [], 3);
    expect(guessed[0]?.state).toBe('done');
    const [task] = endTask(guessed, end({ status: 'failed', summary: 'bad' }), 9);
    expect(task).toMatchObject({ state: 'failed', summary: 'bad', endedAt: 3 });
  });
});

describe('matchInFlight', () => {
  const item = (id: string) => ({
    id,
    type: 'shell',
    description: 'Tail',
    command: '',
    detail: '',
  });

  it('adds what no call announced, and keeps what is listed', () => {
    const tasks = matchInFlight([shell()], [item('shell-1'), item('new')], 5);
    expect(tasks).toMatchObject([
      { id: 'call', state: 'running' },
      { id: 'new', kind: 'shell', title: 'Tail', isBackground: true, state: 'running' },
    ]);
  });

  it('calls a background task missing from the list over', () => {
    expect(matchInFlight([shell()], [], 5)[0]).toMatchObject({ state: 'done', endedAt: 5 });
  });

  it('leaves alone what the list is not about: a subagent the turn waits for', () => {
    const foreground = startCall([], 'a', 'agent', 'Agent', {}, 0);
    const started = startAgent(
      foreground,
      { tool: 'a', agent: 'x', description: '', type: '', isBackground: false },
      0,
    );
    expect(matchInFlight(started, [], 5)[0]?.state).toBe('running');
  });

  it('keeps a word it has no name for', () => {
    const [task] = matchInFlight([], [{ ...item('m'), type: 'MCP task' }], 5);
    expect(task).toMatchObject({ kind: 'other', detail: 'MCP task' });
  });
});

describe('the list as a whole', () => {
  it('stops only what the turn was waiting for', () => {
    const waited = startCall([], 'a', 'agent', 'Agent', {}, 0);
    const tasks = settleForeground([...waited, shell()], 'stopped', 5);
    expect(tasks.map((task) => task.state)).toEqual(['stopped', 'running']);
  });

  it('clears only what has finished, and brings a cleared one back on request', () => {
    const done = { ...shell('old'), state: 'done' as const };
    const cleared = clearFinished([done, shell()]);
    expect(cleared.map((task) => task.isCleared)).toEqual([true, false]);
    expect(revealTasks(cleared, ['old'])[0]?.isCleared).toBe(false);
  });

  it('keeps what is still running when the conversation starts over', () => {
    const done = { ...shell('old'), state: 'done' as const };
    expect(keepRunning([done, shell()]).map((task) => task.id)).toEqual(['call']);
  });

  it('never drops a running task to make room', () => {
    const many = Array.from({ length: 400 }, (_, index) => ({
      ...shell(`old-${index}`),
      state: 'done' as const,
    }));
    const tasks = startCall([shell('live'), ...many], 'new', 'shell', 'Bash', {}, 0);
    expect(tasks).toHaveLength(401 - 1 + 1);
    expect(tasks.some((task) => task.id === 'live')).toBe(true);
    expect(tasks.some((task) => task.id === 'old-0')).toBe(false);
  });

  it('replaces a running command’s output with the latest', () => {
    const tasks = setOutput([{ ...shell(), result: 'a' }], 'shell-1', 'a\nb');
    expect(tasks[0]?.result).toBe('a\nb');
  });
});

describe('a subagent’s worktree', () => {
  const agent = (id: string, cliId: string | null): BackgroundTask => {
    const [task] = startCall([], id, 'agent', 'Agent', { description: 'Look' }, 0);
    return { ...(task as BackgroundTask), cliId };
  };

  it('starts unknown', () => {
    expect(agent('call', 'a1').branch).toBeNull();
  });

  it('is told by the agent’s id or by the call that started it', () => {
    const tasks = [agent('call-1', 'a1'), agent('call-2', 'a2'), shell('sh', 'a1')];
    expect(setBranch(tasks, { agent: 'a1' }, 'worktree-x').map((task) => task.branch)).toEqual([
      'worktree-x',
      null,
      null,
    ]);
    expect(setBranch(tasks, { call: 'call-2' }, 'cm/work/3').map((task) => task.branch)).toEqual([
      null,
      'cm/work/3',
      null,
    ]);
  });

  it('leaves the list as it was when nothing changes', () => {
    const tasks = setBranch([agent('call-1', 'a1')], { agent: 'a1' }, 'worktree-x');
    expect(setBranch(tasks, { agent: 'a1' }, 'worktree-x')).toBe(tasks);
    expect(setBranch(tasks, { agent: 'nobody' }, 'y')).toBe(tasks);
    expect(setBranch(tasks, { call: 'nothing' }, 'y')).toBe(tasks);
  });
});

describe('reading a task', () => {
  it('counts up while running and stops at the end', () => {
    expect(taskDuration(shell(), 4000)).toBe(3000);
    expect(taskDuration({ ...shell(), endedAt: 2000 }, 9000)).toBe(1000);
  });

  it('says nothing of how long a saved one took', () => {
    expect(taskDuration({ ...shell(), startedAt: null }, 9000)).toBeNull();
  });

  it('reads a command’s output without its color codes or the lines it redrew', () => {
    expect(plainOutput('\u001b[32mok\u001b[0m done')).toBe('ok done');
    expect(plainOutput('\u001b]0;title\u0007text')).toBe('text');
    expect(plainOutput('10%\r50%\r100%\nnext\r\n')).toBe('100%\nnext\n');
  });

  it('finds the exit code in the CLI’s line', () => {
    expect(exitOf('Background command "x" completed (exit code 0)')).toEqual({ code: 0, note: '' });
    expect(exitOf('Background command "x" completed (exit code 1: No matches found)')).toEqual({
      code: 1,
      note: 'No matches found',
    });
    expect(exitOf('Agent "x" completed')).toBeNull();
  });
});

describe('what a subagent starts', () => {
  it('names that subagent, from its own call or from its spawn', () => {
    const called = startCall([], 'c2', 'agent', 'Agent', { description: 'Read' }, 0, 'a1');
    const started = startAgent(
      called,
      { tool: 'c2', agent: 'a2', description: 'Read', type: 'Explore', isBackground: false },
      0,
    );
    expect(started[0]).toMatchObject({ cliId: 'a2', parent: 'a1' });
    const spawned = startAgent(
      [],
      {
        tool: null,
        agent: 'a3',
        description: 'Lex',
        type: 'Explore',
        isBackground: true,
        parent: 'a2',
      },
      0,
    );
    expect(spawned[0]?.parent).toBe('a2');
  });

  it('names no subagent for the main loop’s, nor for one that names itself', () => {
    const main = startCall([], 'c1', 'agent', 'Agent', {}, 0);
    expect(main[0]).not.toHaveProperty('parent');
    const odd = startAgent(
      [],
      { tool: null, agent: 'a1', description: '', type: '', isBackground: true, parent: 'a1' },
      0,
    );
    expect(odd[0]).not.toHaveProperty('parent');
  });
});
