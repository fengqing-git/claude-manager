import { describe, expect, it } from 'vitest';
import type { ToolChild } from './chatModel';
import type { ChatUsage } from './protocol';
import { changedFiles, showsCost } from './turnSummary';

const call = (tool: string, input: unknown, over: Partial<ToolChild> = {}): ToolChild => ({
  id: `${tool}-${JSON.stringify(input)}`,
  tool,
  input,
  state: 'done',
  output: '',
  ...over,
});

describe('changedFiles', () => {
  it('counts each file a finished edit wrote once', () => {
    expect(
      changedFiles([
        call('Edit', { file_path: '/a.rs' }),
        call('Edit', { file_path: '/a.rs' }, { id: 'again' }),
        call('Write', { file_path: '/b.rs' }),
        call('MultiEdit', { file_path: '/c.rs' }),
        call('NotebookEdit', { notebook_path: '/d.ipynb' }),
      ]),
    ).toBe(4);
  });

  it('leaves out edits that failed, were refused or are still running, and every other tool', () => {
    expect(
      changedFiles([
        call('Edit', { file_path: '/a.rs' }, { state: 'error' }),
        call('Edit', { file_path: '/b.rs' }, { state: 'error', blocked: 'worktree' }),
        call('Write', { file_path: '/c.rs' }, { state: 'running' }),
        call('Edit', { file_path: '/d.rs' }, { state: 'stopped' }),
        call('Read', { file_path: '/e.rs' }),
        call('Bash', { command: 'touch f' }),
        call('Edit', {}),
      ]),
    ).toBe(0);
  });

  it('goes by the path the result names, when it names one', () => {
    const edit = call(
      'Edit',
      { file_path: 'src/a.rs' },
      {
        detail: { kind: 'patch', path: '/work/src/a.rs', hunks: [], isNewFile: false, cutLines: 0 },
      },
    );
    expect(changedFiles([edit, call('Write', { file_path: '/work/src/a.rs' })])).toBe(1);
  });
});

describe('showsCost', () => {
  const usage = (rateLimits: ChatUsage['rateLimits']): ChatUsage => ({
    contextTokens: null,
    contextWindow: null,
    contextPercent: null,
    rateLimits,
    costUsd: 1,
  });

  it('shows a cost only for a session billed by usage', () => {
    expect(showsCost(usage([]))).toBe(true);
    expect(showsCost(usage([{ kind: 'five_hour', percentUsed: 12, resetsAt: null }]))).toBe(false);
    expect(showsCost(null)).toBe(false);
  });
});
