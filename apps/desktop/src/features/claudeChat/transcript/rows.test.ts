import { describe, expect, it } from 'vitest';
import type { ChatItem } from '../chatModel';
import {
  drawnItems,
  groupRows,
  openingPromptId,
  rowIndexOf,
  segmentRows,
  segmentStartBefore,
  turnCalls,
} from './rows';

const prompt = (id: string): ChatItem => ({ kind: 'user', id, text: id, images: [] });
const reply = (id: string): ChatItem => ({ kind: 'assistant', id, text: id });
const read = (id: string): ChatItem => ({
  kind: 'tool',
  id,
  tool: 'Read',
  input: {},
  state: 'done',
  output: '',
});
const team = (id: string, tool: string): ChatItem => ({
  kind: 'tool',
  id,
  tool: `mcp__team__${tool}`,
  input: { account: 'Lucky', title: id },
  state: 'done',
  output: '',
});
const summary = (id: string): ChatItem => ({
  kind: 'turn_summary',
  id,
  files: 0,
  durationMs: 1000,
  tokens: null,
  costUsd: null,
});
const ended = (id: string): ChatItem => ({
  kind: 'task_result',
  id,
  taskId: 'bash_1',
  taskKind: 'shell',
  title: 'npm test',
  state: 'done',
  summary: '',
  durationMs: null,
});

const turns = (items: readonly ChatItem[]) =>
  segmentRows(groupRows(items)).flatMap((segment) => (segment.kind === 'turn' ? [segment] : []));

describe('segments split at a summary', () => {
  it('closes a turn at its summary, and keys what follows by that summary', () => {
    const [turn, after] = turns([prompt('p1'), reply('a'), summary('s1'), ended('e1')]);
    expect(turn).toMatchObject({ key: 'turn-p1', summary: { id: 's1' }, hasLine: true });
    expect(turn?.rows.map((row) => row.id)).toEqual(['a']);
    expect(after).toMatchObject({ key: 'turn-s1', summary: null });
    expect(after?.rows.map((row) => row.id)).toEqual(['e1']);
  });

  it('gives what follows a summary a line only when Claude replied or called a tool in it', () => {
    expect(turns([prompt('p1'), reply('a'), summary('s1'), ended('e1')])[1]).toMatchObject({
      hasLine: false,
    });
    expect(turns([prompt('p1'), summary('s1'), reply('late')])[1]).toMatchObject({
      hasLine: true,
    });
    expect(turns([prompt('p1'), summary('s1'), read('t')])[1]).toMatchObject({ hasLine: true });
  });

  it('keeps the line of a saved turn, which has no summary', () => {
    expect(turns([prompt('p1'), reply('a')])[0]).toMatchObject({ summary: null, hasLine: true });
  });

  it('keeps a turn in place as its summary arrives', () => {
    const before = turns([prompt('p1'), reply('a')]);
    const after = turns([prompt('p1'), reply('a'), summary('s1')]);
    expect(after[0]?.key).toBe(before[0]?.key);
  });

  it('starts the window after the last prompt or summary above it', () => {
    const rows = groupRows([prompt('p1'), reply('a'), summary('s1'), ended('e1'), reply('b')]);
    expect(segmentStartBefore(rows, 3)).toEqual({ after: 's1', isAfterSummary: true });
    expect(segmentStartBefore(rows, 2)).toEqual({ after: 'p1', isAfterSummary: false });
    expect(segmentStartBefore(rows, 0)).toEqual({ after: null, isAfterSummary: false });
    const [first] = segmentRows(rows.slice(3), 's1', true);
    expect(first).toMatchObject({ key: 'turn-s1', hasLine: true });
  });
});

describe('what find looks through', () => {
  it('is every drawn item in order, the calls of a line included, the summaries left out', () => {
    const rows = groupRows([
      prompt('p1'),
      read('r1'),
      read('r2'),
      reply('a'),
      summary('s1'),
      ended('e1'),
    ]);
    expect(drawnItems(rows).map((item) => item.id)).toEqual(['p1', 'r1', 'r2', 'a', 'e1']);
    const index = rowIndexOf(rows);
    expect(index.get('r2')).toBe(index.get('r1'));
    expect(index.get('a')).toBe(2);
  });

  it('counts the calls of a turn for its files', () => {
    const rows = groupRows([prompt('p1'), read('r1'), reply('a'), read('r2')]);
    expect(turnCalls(rows).map((call) => call.id)).toEqual(['r1', 'r2']);
  });

  it('reaches the calls of handed-over tasks and of the team steps between them', () => {
    const rows = groupRows(
      [prompt('p1'), team('d1', 'delegate'), team('w1', 'wait'), team('w2', 'wait'), reply('a')],
      true,
    );
    expect(rows.map((row) => row.kind)).toEqual(['user', 'teamTask', 'teamSteps', 'assistant']);
    expect(drawnItems(rows).map((item) => item.id)).toEqual(['p1', 'd1', 'w1', 'w2', 'a']);
    const index = rowIndexOf(rows);
    expect([index.get('d1'), index.get('w1'), index.get('w2')]).toEqual([1, 2, 2]);
    expect(turnCalls(rows).map((call) => call.id)).toEqual(['d1', 'w1', 'w2']);
  });

  it('draws the cards of a conversation from 桌面版, whose plugin names the team server', () => {
    const fromDesktop = (id: string, tool: string): ChatItem => ({
      ...(team(id, tool) as ChatItem & { kind: 'tool' }),
      tool: `mcp__plugin_cm-desktop_team__${tool}`,
    });
    const rows = groupRows(
      [
        prompt('p1'),
        fromDesktop('d1', 'delegate'),
        fromDesktop('w1', 'wait'),
        fromDesktop('c1', 'create_tasks'),
        reply('a'),
      ],
      true,
    );
    expect(rows.map((row) => row.kind)).toEqual([
      'user',
      'teamTask',
      'teamSteps',
      'teamTask',
      'assistant',
    ]);
  });

  it('gives what follows a summary a line when Claude handed a task over in it', () => {
    expect(turns([prompt('p1'), summary('s1'), team('d1', 'delegate')])[1]).toMatchObject({
      hasLine: true,
    });
  });
});

describe('the message a conversation opens with', () => {
  const notice = (code: 'history_partial' | 'history_failed'): ChatItem => ({
    kind: 'notice',
    id: 'history-note',
    code,
    detail: '',
  });

  it('is the first prompt, whatever comes before it that is no prompt', () => {
    expect(openingPromptId(groupRows([notice('history_failed'), prompt('a'), prompt('b')]))).toBe(
      'a',
    );
    expect(openingPromptId([])).toBeNull();
  });

  it('is unknown while earlier rows are still to load, or the history was cut short', () => {
    expect(openingPromptId(groupRows([prompt('a')]), true)).toBeNull();
    expect(openingPromptId(groupRows([notice('history_partial'), prompt('b')]))).toBeNull();
  });
});
