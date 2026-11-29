import { describe, expect, it } from 'vitest';
import {
  applyBridgeMessage,
  type ChatItem,
  type ChatState,
  DOCUMENTED_STYLES,
  fallBack,
  INITIAL_CHAT,
} from './chatModel';
import type { BridgeMessage, ChatEvent } from './protocol';

const event = (value: ChatEvent): BridgeMessage => ({ type: 'event', event: value });
const play = (messages: BridgeMessage[], from: ChatState = INITIAL_CHAT, now = 1000) =>
  messages.reduce((state, message) => applyBridgeMessage(state, message, now), from);
const kinds = (state: ChatState) => state.items.map((item) => item.kind);
const summaryOf = (state: ChatState) =>
  state.items.findLast((item) => item.kind === 'turn_summary') as
    | Extract<ChatItem, { kind: 'turn_summary' }>
    | undefined;

const start = (id: string, tool: string, input: unknown, agent: string | null = null) =>
  event({ kind: 'tool_start', id, tool, input, agent });
const end = (
  id: string,
  over: Partial<Extract<ChatEvent, { kind: 'tool_end' }>> = {},
): BridgeMessage =>
  event({
    kind: 'tool_end',
    id,
    isError: false,
    text: '',
    agent: null,
    task: null,
    worktree: null,
    ...over,
  });

describe('the row that closes a turn', () => {
  it('comes after the turn’s own words and its notice, with the CLI’s numbers', () => {
    const state = play([
      event({ kind: 'user', text: 'fix it', origin: 'composer', images: 0 }),
      event({ kind: 'turn_start', turn: 't' }),
      event({
        kind: 'turn_end',
        turn: 't',
        reason: 'error',
        detail: 'limit',
        durationMs: 72000,
        usage: { input: 1, output: 8400, cacheRead: 2, cacheWrite: 3 },
        costUsd: 0.42,
      }),
    ]);
    expect(kinds(state)).toEqual(['user', 'notice', 'turn_summary']);
    expect(summaryOf(state)).toMatchObject({
      files: 0,
      durationMs: 72000,
      tokens: { input: 1, output: 8400, cacheRead: 2, cacheWrite: 3 },
      costUsd: 0.42,
    });
  });

  it('counts the files of this turn’s finished edits, and of its own subagents’ steps', () => {
    const state = play([
      event({ kind: 'user', text: 'earlier', origin: 'composer', images: 0 }),
      start('old', 'Edit', { file_path: '/old.rs' }),
      end('old'),
      event({ kind: 'turn_start', turn: 't0' }),
      event({ kind: 'turn_end', turn: 't0', reason: 'answer', detail: '' }),
      event({ kind: 'user', text: 'now', origin: 'composer', images: 0 }),
      event({ kind: 'turn_start', turn: 't' }),
      start('e1', 'Edit', { file_path: '/a.rs' }),
      end('e1'),
      start('e2', 'Edit', { file_path: '/a.rs' }),
      end('e2'),
      start('e3', 'Write', { file_path: '/b.rs' }),
      end('e3', { isError: true, text: 'denied' }),
      start('ag', 'Agent', { description: 'helper', prompt: 'go' }),
      event({
        kind: 'agent_start',
        tool: 'ag',
        agent: 'a1',
        description: 'helper',
        type: 'general',
        isBackground: false,
      }),
      start('s1', 'Write', { file_path: '/c.rs' }, 'a1'),
      end('s1', { agent: 'a1' }),
      event({ kind: 'agent_end', agent: 'a1', reason: 'answer', answer: 'done' }),
      end('ag'),
      start('e4', 'Edit', { file_path: '/d.rs' }),
      event({ kind: 'turn_end', turn: 't', reason: 'aborted', detail: '' }),
    ]);
    // a.rs once, c.rs from the subagent; not the failed b.rs, the stopped d.rs or the last turn's.
    expect(summaryOf(state)?.files).toBe(2);
    expect(state.items.filter((item) => item.kind === 'turn_summary')).toHaveLength(2);
  });

  it('times the turn itself and counts the status line’s tokens when the CLI gave none', () => {
    const running = play([event({ kind: 'turn_start', turn: 't' })], INITIAL_CHAT, 1000);
    const counted = play([event({ kind: 'tokens', output: 1500 })], running, 2000);
    const ended = play(
      [event({ kind: 'turn_end', turn: 't', reason: 'answer', detail: '' })],
      counted,
      61000,
    );
    expect(summaryOf(ended)).toMatchObject({
      durationMs: 60000,
      tokens: { input: 0, output: 1500, cacheRead: 0, cacheWrite: 0 },
      costUsd: null,
    });
    const quiet = play(
      [event({ kind: 'turn_end', turn: 't', reason: 'answer', detail: '' })],
      running,
    );
    expect(summaryOf(quiet)?.tokens).toBeNull();
  });

  it('marks the end unseen, and a new turn or the fall back clears it', () => {
    const ended = play([
      event({ kind: 'turn_start', turn: 't' }),
      event({ kind: 'turn_end', turn: 't', reason: 'answer', detail: '' }),
    ]);
    expect(ended.hasUnseenEnd).toBe(true);
    expect(play([event({ kind: 'turn_start', turn: 't2' })], ended).hasUnseenEnd).toBe(false);
    expect(fallBack(ended, 'bridge_ended').hasUnseenEnd).toBe(false);
  });
});

describe('the row for a background task that ended', () => {
  const background = [
    start('b', 'Bash', { command: 'npm run build', run_in_background: true }),
    end('b', { task: { id: 'bash_7', name: 'build' } }),
  ];
  const results = (state: ChatState) =>
    state.items.filter((item) => item.kind === 'task_result') as Extract<
      ChatItem,
      { kind: 'task_result' }
    >[];

  it('is added when the CLI says the task ended, and a later word updates it in place', () => {
    const ended = play([
      ...background,
      event({
        kind: 'task_end',
        task: 'bash_7',
        tool: null,
        status: 'completed',
        summary: 'done (exit code 0)',
        result: '',
      }),
      event({ kind: 'text', turn: 't', block: '0', text: 'later' }),
    ]);
    expect(results(ended)).toEqual([
      {
        kind: 'task_result',
        id: 'task-result-b',
        taskId: 'b',
        taskKind: 'shell',
        title: 'npm run build',
        state: 'done',
        summary: 'done (exit code 0)',
        durationMs: 0,
      },
    ]);
    const again = play(
      [
        event({
          kind: 'task_end',
          task: 'bash_7',
          tool: null,
          status: 'failed',
          summary: 'failed (exit code 1)',
          result: '',
        }),
      ],
      ended,
    );
    expect(results(again)).toHaveLength(1);
    expect(kinds(again).indexOf('task_result')).toBe(kinds(ended).indexOf('task_result'));
    expect(results(again)[0]).toMatchObject({ state: 'failed', summary: 'failed (exit code 1)' });
  });

  it('is stopped at once when a stop worked, and the CLI’s notification only updates it', () => {
    const stopped = play([
      ...background,
      event({ kind: 'task_stop', requestId: 's-1', task: 'bash_7', ok: true, text: '' }),
    ]);
    expect(stopped.tasks[0]).toMatchObject({ state: 'stopped' });
    expect(results(stopped)).toMatchObject([{ state: 'stopped' }]);
    const told = play(
      [
        event({
          kind: 'task_end',
          task: 'bash_7',
          tool: null,
          status: 'killed',
          summary: 'killed',
          result: '',
        }),
      ],
      stopped,
    );
    expect(results(told)).toMatchObject([{ state: 'stopped', summary: 'killed' }]);
  });

  it('is not added for a refused stop', () => {
    const refused = play([
      ...background,
      event({ kind: 'task_stop', requestId: 's-1', task: 'bash_7', ok: false, text: 'no' }),
    ]);
    expect(refused.tasks[0]).toMatchObject({ state: 'running' });
    expect(results(refused)).toEqual([]);
  });

  it('is added for a background subagent’s end, and never for one the turn waited for', () => {
    const agents = play([
      start('bg', 'Agent', { description: 'scan', run_in_background: true }),
      event({
        kind: 'agent_start',
        tool: 'bg',
        agent: 'a1',
        description: 'scan',
        type: 'Explore',
        isBackground: true,
      }),
      start('fg', 'Agent', { description: 'inline' }),
      event({
        kind: 'agent_start',
        tool: 'fg',
        agent: 'a2',
        description: 'inline',
        type: 'Explore',
        isBackground: false,
      }),
      event({ kind: 'agent_end', agent: 'a2', reason: 'answer', answer: '' }),
      event({ kind: 'agent_end', agent: 'a1', reason: 'aborted', answer: '' }),
    ]);
    expect(results(agents)).toMatchObject([
      { taskId: 'bg', taskKind: 'agent', title: 'scan', state: 'stopped' },
    ]);
  });

  it('is not added when a task’s end is only inferred from the in-flight list', () => {
    const inferred = play([...background, event({ kind: 'tasks_inflight', tasks: [] })]);
    expect(inferred.tasks[0]).toMatchObject({ state: 'done' });
    expect(results(inferred)).toEqual([]);
  });
});

describe('fast mode and the output style', () => {
  const modes = (over: Partial<Extract<ChatEvent, { kind: 'modes' }>> = {}): BridgeMessage =>
    event({
      kind: 'modes',
      fast: false,
      outputStyle: null,
      outputStyles: ['default', 'Concise'],
      isStyleListComplete: true,
      isStyleLocked: false,
      ...over,
    });

  it('starts with the documented styles and fast mode unknown', () => {
    expect(INITIAL_CHAT.modes).toMatchObject({
      isFast: null,
      outputStyle: null,
      outputStyles: DOCUMENTED_STYLES,
      isStyleListComplete: false,
    });
  });

  it('takes the styles from every reading, and fast mode only while it is unknown', () => {
    const read = play([modes({ fast: true, isStyleLocked: true })]);
    expect(read.modes).toMatchObject({
      isFast: true,
      outputStyles: ['default', 'Concise'],
      isStyleListComplete: true,
      isStyleLocked: true,
    });
    const again = play([modes({ fast: false, outputStyle: 'Concise' })], read);
    expect(again.modes).toMatchObject({
      isFast: true,
      outputStyle: 'Concise',
      isStyleLocked: false,
    });
    const empty = play([modes({ outputStyles: [] })]);
    expect(empty.modes).toMatchObject({
      outputStyles: DOCUMENTED_STYLES,
      isStyleListComplete: false,
    });
  });

  it('follows a `/fast` typed in the terminal by its words, else by the setting', () => {
    const typed = (text: string, setting: boolean | null) =>
      event({ kind: 'fast', requestId: null, isOn: null, text, setting });
    expect(play([typed('Fast mode ON', false)]).modes.isFast).toBe(true);
    expect(play([typed('', false)]).modes.isFast).toBe(false);
    expect(play([typed('Fast mode requires usage credits', null)]).modes.isFast).toBeNull();
  });

  it('leaves the view’s own answers to whoever asked', () => {
    const before = play([modes()]);
    for (const answer of [
      event({ kind: 'fast', requestId: 'm-1', isOn: true, text: 'Fast mode ON', setting: true }),
      event({
        kind: 'output_style',
        requestId: 'm-2',
        name: 'Concise',
        current: 'Concise',
        text: '',
      }),
      event({ kind: 'prompt_filled', requestId: 'p-1', isFilled: true, refusal: null }),
    ]) {
      expect(play([answer], before)).toBe(before);
    }
  });
});
