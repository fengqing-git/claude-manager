import { describe, expect, it, vi } from 'vitest';
import { groupRows } from './ChatTranscript';
import type { ChatItem, ToolItem } from './chatModel';

vi.mock('@/ipc/DaemonProvider', () => ({ useHost: () => ({}) }));

const tool = (id: string): ToolItem => ({
  kind: 'tool',
  id,
  tool: 'Read',
  input: {},
  state: 'done',
  output: '',
});
const task = (id: string): ToolItem => ({ ...tool(id), tool: 'Agent', isTask: true });

describe('groupRows', () => {
  it('joins tools next to each other and keeps the rest apart', () => {
    const items: ChatItem[] = [
      tool('a'),
      tool('b'),
      { kind: 'assistant', id: 'text', text: 'hi' },
      tool('c'),
    ];
    const rows = groupRows(items);
    expect(rows.map((row) => row.kind)).toEqual(['tools', 'assistant', 'tools']);
    expect(rows[0]).toMatchObject({ tools: [{ id: 'a' }, { id: 'b' }] });
  });

  it('leaves out what is answered elsewhere: waiting questions and quiet tools', () => {
    const waiting: ChatItem = {
      kind: 'request',
      id: 'r',
      request: 'permission',
      tool: 'Bash',
      input: {},
      canRemember: false,
      state: 'pending',
      summary: '',
      suggestions: [],
    };
    const quiet: ToolItem = { ...tool('q'), tool: 'AskUserQuestion' };
    expect(groupRows([waiting, quiet])).toEqual([]);
  });

  it('leaves no row for a question its stopped turn withdrew', () => {
    const withdrawn: ChatItem = {
      kind: 'request',
      id: 'r',
      request: 'question',
      tool: 'AskUserQuestion',
      input: {},
      canRemember: false,
      state: 'cancelled',
      summary: '',
      suggestions: [],
    };
    expect(groupRows([withdrawn])).toEqual([]);
  });

  it('keeps a line whole across an answered permission', () => {
    const settled: ChatItem = {
      kind: 'request',
      id: 'r',
      request: 'permission',
      tool: 'Bash',
      input: {},
      canRemember: false,
      state: 'allowed',
      summary: '',
      suggestions: [],
    };
    expect(groupRows([tool('a'), settled, tool('b')]).map((row) => row.kind)).toEqual(['tools']);
  });

  it('keeps a row for a permission whose yes is remembered beyond the call', () => {
    const remembered: ChatItem = {
      kind: 'request',
      id: 'r',
      request: 'permission',
      tool: 'Bash',
      input: {},
      canRemember: true,
      state: 'allowed',
      summary: '這段對話都允許 Bash(npm test)',
      suggestions: [],
    };
    expect(groupRows([tool('a'), remembered, tool('b')]).map((row) => row.kind)).toEqual([
      'tools',
      'request',
      'tools',
    ]);
    // A refusal says nothing here, with or without a note: Claude's reply says what came of it.
    expect(groupRows([{ ...remembered, state: 'denied', summary: '' }])).toEqual([]);
  });

  it('keeps a row for a permission the organization did not let stand', () => {
    const overruled: ChatItem = {
      kind: 'request',
      id: 'r',
      request: 'permission',
      tool: 'Bash',
      input: {},
      canRemember: false,
      state: 'allowed',
      summary: '',
      suggestions: [],
      settled: { outcome: 'denied', reason: 'Refused by policy.' },
    };
    expect(groupRows([tool('a'), overruled, tool('b')]).map((row) => row.kind)).toEqual([
      'tools',
      'request',
      'tools',
    ]);
  });

  it('gives what lives in the tasks panel a line of its own, side by side ones sharing it', () => {
    const rows = groupRows([tool('a'), task('b'), task('c'), tool('d')]);
    expect(rows.map((row) => row.kind)).toEqual(['tools', 'tasks', 'tools']);
    expect(rows[1]).toMatchObject({ tools: [{ id: 'b' }, { id: 'c' }] });
  });

  it('starts a new task line after anything said between them', () => {
    const said: ChatItem = { kind: 'assistant', id: 'text', text: 'hi' };
    const thought: ChatItem = { kind: 'thinking', id: 't', text: 'hm', startedAt: 0, endedAt: 0 };
    expect(groupRows([task('a'), said, task('b')]).map((row) => row.kind)).toEqual([
      'tasks',
      'assistant',
      'tasks',
    ]);
    expect(groupRows([task('a'), thought, task('b')]).map((row) => row.kind)).toEqual([
      'tasks',
      'thinking',
      'tasks',
    ]);
  });

  it('leaves a saved session’s calls in the line, having no panel to lead to', () => {
    const saved: ToolItem = { ...tool('b'), tool: 'Agent' };
    expect(groupRows([tool('a'), saved]).map((row) => row.kind)).toEqual(['tools']);
  });

  it('folds thinking between calls into the line, and leaves it alone before an answer', () => {
    const thought = (id: string): ChatItem => ({
      kind: 'thinking',
      id,
      text: 'hm',
      startedAt: 0,
      endedAt: 0,
    });
    const rows = groupRows([
      thought('t1'),
      tool('a'),
      thought('t2'),
      tool('b'),
      thought('t3'),
      { kind: 'assistant', id: 'text', text: 'hi' },
      thought('t4'),
    ]);
    expect(rows.map((row) => row.kind)).toEqual(['tools', 'thinking', 'assistant', 'thinking']);
    expect(rows[0]).toMatchObject({
      entries: [{ id: 't1' }, { id: 'a' }, { id: 't2' }, { id: 'b' }],
    });
  });

  it('keeps thinking after the last call in its line while the line is open', () => {
    const rows = groupRows([
      tool('a'),
      { kind: 'thinking', id: 't', text: 'hm', startedAt: 0, endedAt: 0 },
    ]);
    expect(rows.map((row) => row.kind)).toEqual(['tools']);
  });
});

describe('where the session’s worktree changed', () => {
  const moved = (id: string, change: 'created' | 'entered' | 'left'): ChatItem => ({
    kind: 'worktree',
    id,
    change,
    name: 'fix-login',
    branch: 'worktree-fix-login',
    base: change === 'created' ? 'fresh' : null,
    defaultBranch: change === 'created' ? 'main' : null,
  });

  it('is a row of its own, between the calls before it and the calls after', () => {
    const rows = groupRows([tool('a'), tool('b'), moved('c', 'entered'), tool('d')]);
    expect(rows.map((row) => row.kind)).toEqual(['tools', 'worktree', 'tools']);
    expect(rows[0]).toMatchObject({ tools: [{ id: 'a' }, { id: 'b' }] });
    expect(rows[2]).toMatchObject({ tools: [{ id: 'd' }] });
  });

  it('keeps the place of the call it took over from, by its id', () => {
    const running: ToolItem = { ...tool('c'), tool: 'EnterWorktree', state: 'running' };
    const before = groupRows([running]);
    const after = groupRows([moved('c', 'entered')]);
    expect(before.map((row) => [row.kind, row.id])).toEqual([['tools', 'c']]);
    expect(after.map((row) => [row.kind, row.id])).toEqual([['worktree', 'c']]);
  });

  it('comes first in a conversation that started in a worktree', () => {
    const rows = groupRows([
      moved('worktree-start', 'created'),
      { kind: 'user', id: 'u', text: 'hi', images: [] },
    ]);
    expect(rows.map((row) => row.kind)).toEqual(['worktree', 'user']);
  });
});

describe('thinking with nothing to read', () => {
  const thinking = (id: string, text: string): ChatItem => ({
    kind: 'thinking',
    id,
    text,
    startedAt: 0,
    endedAt: 0,
  });
  const answer: ChatItem = { kind: 'assistant', id: 'a', text: 'Done.' };

  it('leaves no row, whether empty or only white space', () => {
    expect(groupRows([thinking('t1', ''), thinking('t2', ' \n '), answer])).toEqual([answer]);
  });

  it('leaves nothing inside a group of tool calls either', () => {
    const [row] = groupRows([tool('one'), thinking('t', ''), tool('two')]);
    expect(row).toMatchObject({ kind: 'tools' });
    if (row?.kind !== 'tools') throw new Error('expected a tools row');
    expect(row.entries.map((entry) => entry.id)).toEqual(['one', 'two']);
  });

  it('keeps thinking that has something to read, and shows it once its text arrives', () => {
    const readable = thinking('t', 'First look at the login code.');
    expect(groupRows([readable, answer])).toEqual([readable, answer]);
    expect(groupRows([thinking('t', '')])).toEqual([]);
    expect(groupRows([thinking('t', 'Now it has text')])).toHaveLength(1);
  });
});
