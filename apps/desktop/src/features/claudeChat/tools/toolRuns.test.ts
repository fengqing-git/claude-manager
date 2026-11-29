import { describe, expect, it } from 'vitest';
import type { ToolItem } from '../chatModel';
import { type RunPart, splitRun, type ThinkingEntry, type ToolEntry } from './toolRuns';

function tool(id: string, name: string, overrides: Partial<ToolItem> = {}): ToolItem {
  return { kind: 'tool', id, tool: name, input: {}, state: 'done', output: '', ...overrides };
}

function thinking(id: string): ThinkingEntry {
  return { kind: 'thinking', id, text: id, startedAt: 0, endedAt: 0 };
}

const refused = (id: string, name: string) =>
  tool(id, name, { state: 'error', output: 'isolated', blocked: 'worktree' });

/** `call:a`, `group:a,b` (`!` when it is told as the reason), `thinking:t`. */
function shape(parts: readonly RunPart[]): string[] {
  return parts.map((part) => {
    if (part.kind === 'call') return `call:${part.id}`;
    if (part.kind === 'thinking') return `thinking:${part.id}`;
    const ids = part.entries.map((entry) => entry.id).join(',');
    return `group${part.isExplained ? '!' : ''}:${ids}`;
  });
}

describe('splitRun', () => {
  it('gives each call that does something a line, and lets the ones that only look share one', () => {
    const entries: ToolEntry[] = [
      tool('r1', 'Read'),
      tool('g1', 'Grep'),
      tool('b1', 'Bash'),
      tool('e1', 'Edit'),
      tool('w1', 'WebSearch'),
      tool('f1', 'WebFetch'),
      tool('m1', 'mcp__x__y'),
    ];
    expect(shape(splitRun(entries))).toEqual([
      'group:r1,g1',
      'call:b1',
      'call:e1',
      'group:w1,f1',
      'call:m1',
    ]);
  });

  it('keeps a lone look a line of its own kind, so it can take the next look in', () => {
    expect(shape(splitRun([tool('b1', 'Bash'), tool('r1', 'Read')]))).toEqual([
      'call:b1',
      'group:r1',
    ]);
  });

  it('keeps thinking between two looks in their line, and between two lines on its own', () => {
    const entries: ToolEntry[] = [
      thinking('t0'),
      tool('r1', 'Read'),
      thinking('t1'),
      tool('r2', 'Read'),
      thinking('t2'),
      tool('b1', 'Bash'),
      thinking('t3'),
    ];
    expect(shape(splitRun(entries))).toEqual([
      'thinking:t0',
      'group:r1,t1,r2',
      'thinking:t2',
      'call:b1',
      'thinking:t3',
    ]);
  });

  it('keeps thinking after the last look in its line', () => {
    expect(shape(splitRun([tool('r1', 'Read'), thinking('t1')]))).toEqual(['group:r1,t1']);
  });

  it('tells what the worktree’s isolation refused as one reason, beside what got through', () => {
    const entries: ToolEntry[] = [
      tool('b1', 'Bash'),
      refused('e1', 'Edit'),
      refused('w1', 'Write'),
      tool('e2', 'Edit'),
      tool('r1', 'Read'),
      refused('r2', 'Read'),
    ];
    expect(shape(splitRun(entries))).toEqual([
      'call:b1',
      'group!:e1,w1',
      'call:e2',
      // A refused look stays among the looks, marked on their line.
      'group:r1,r2',
    ]);
    expect(shape(splitRun([refused('r1', 'Read')]))).toEqual(['group!:r1']);
  });
});
