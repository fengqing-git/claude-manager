import { describe, expect, it } from 'vitest';
import type { ChatItem, ToolItem } from '../chatModel';
import { longChatItems } from './fixtures/longChat';
import { keepUnchangedRows, keepUnchangedSegments } from './keptRows';
import { groupRows, segmentRows } from './rows';

const prompt = (id: string): ChatItem => ({ kind: 'user', id, text: id, images: [] });
const reply = (id: string, text = id): ChatItem => ({ kind: 'assistant', id, text });
const read = (id: string, state: ToolItem['state'] = 'done'): ToolItem => ({
  kind: 'tool',
  id,
  tool: 'Read',
  input: { file_path: `/src/${id}.ts` },
  state,
  output: '',
});

/** The items with the one named `id` replaced, as the reducer replaces a changed item. */
function changed(items: readonly ChatItem[], id: string, change: Partial<ChatItem>): ChatItem[] {
  return items.map((item) => (item.id === id ? ({ ...item, ...change } as ChatItem) : item));
}

describe('keepUnchangedRows', () => {
  it('gives back the rows drawn last when the items group the same', () => {
    const items = [prompt('p1'), read('r1'), read('r2'), reply('a1')];
    const drawn = groupRows(items);
    expect(keepUnchangedRows(groupRows(items), drawn)).toBe(drawn);
  });

  it('keeps every row but the one a streamed chunk grew', () => {
    const items = longChatItems(400);
    const drawn = groupRows(items);
    const last = items[items.length - 2];
    if (last?.kind !== 'assistant') throw new Error('the fixture ends a turn with a reply');
    const next = keepUnchangedRows(
      groupRows(changed(items, last.id, { text: `${last.text} more` })),
      drawn,
    );
    expect(next).not.toBe(drawn);
    const replaced = next.filter((row, at) => row !== drawn[at]);
    expect(replaced.map((row) => row.id)).toEqual([last.id]);
  });

  it('draws a group of calls again only when one of its calls changed', () => {
    const items = [prompt('p1'), read('r1'), read('r2', 'running'), reply('a1'), read('r3')];
    const drawn = groupRows(items);
    const next = keepUnchangedRows(groupRows(changed(items, 'r2', { state: 'done' })), drawn);
    expect(next[1]).not.toBe(drawn[1]);
    expect(next[1]).toMatchObject({ kind: 'tools', id: 'r1' });
    expect(next[0]).toBe(drawn[0]);
    expect(next[2]).toBe(drawn[2]);
    expect(next[3]).toBe(drawn[3]);
  });

  it('draws a group again when the command it asks after gets its name', () => {
    const look: ToolItem = {
      ...read('r1'),
      tool: 'mcp__host__job_read',
      input: { job: 'j7' },
      output: 'job j7: running',
    };
    const start: ToolItem = {
      ...read('s1'),
      tool: 'mcp__host__job_start',
      input: { command: 'pnpm build' },
      output: 'started job j7 (pid 1)',
    };
    const drawn = groupRows([look, reply('a1')]);
    const items = [start, reply('a0'), look, reply('a1')];
    const next = keepUnchangedRows(groupRows(items), drawn);
    expect(next[2]).not.toBe(drawn[0]);
    expect(next[2]).toMatchObject({ jobs: new Map([['j7', 'pnpm build']]) });
    expect(keepUnchangedRows(groupRows(items), next)).toBe(next);
  });

  it('keeps the rows that stay when the oldest turn falls off the front', () => {
    // Forty whole turns of eleven items each.
    const items = longChatItems(440);
    const drawn = groupRows(items);
    const next = keepUnchangedRows(groupRows([...items.slice(11), prompt('new')]), drawn);
    const kept = next.filter((row) => drawn.includes(row));
    expect(kept.length).toBe(next.length - 1);
  });
});

describe('keepUnchangedSegments', () => {
  it('keeps the turns whose rows stayed, and makes the one that grew anew', () => {
    const items = [prompt('p1'), reply('a1'), prompt('p2'), reply('b1')];
    const drawnRows = groupRows(items);
    const drawn = segmentRows(drawnRows);
    const rows = keepUnchangedRows(groupRows(changed(items, 'b1', { text: 'b1 more' })), drawnRows);
    const next = keepUnchangedSegments(segmentRows(rows), drawn);
    expect(next.map((segment, at) => segment === drawn[at])).toEqual([true, true, true, false]);
  });
});
