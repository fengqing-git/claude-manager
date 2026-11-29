import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { ToolItem } from './chatModel';
import {
  groupDiffStats,
  inputDiff,
  isAllRefused,
  paramRows,
  permissionDetail,
  summarizeTools,
  toolTitle,
} from './toolActivity';

const t = i18n.t.bind(i18n);

function tool(name: string, input: unknown, state: ToolItem['state'] = 'done'): ToolItem {
  return { kind: 'tool', id: name, tool: name, input, state, output: '' };
}

describe('tool activity lines', () => {
  beforeAll(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('names one call by what it did', () => {
    expect(toolTitle(tool('Read', { file_path: '/a/zoom.png' }), false, t)).toBe('讀取了 zoom.png');
    expect(toolTitle(tool('Read', { file_path: '/a/zoom.png' }), true, t)).toBe(
      '正在讀取 zoom.png',
    );
    expect(toolTitle(tool('Bash', { command: 'ls', description: '列出檔案' }), false, t)).toBe(
      '列出檔案',
    );
    expect(toolTitle(tool('mcp__x__y', {}), false, t)).toBe('使用了 x · y');
  });

  it('sums a group up by kind, and says what failed', () => {
    const tools = [
      tool('Bash', { command: 'a' }),
      tool('Bash', { command: 'b' }, 'error'),
      tool('Read', { file_path: '/x/one.ts' }),
    ];
    expect(summarizeTools(tools, t)).toBe('執行了 2 個指令、讀取了 one.ts（1 個失敗）');
  });

  it('does not say a file was created, edited or read when the call failed or the person refused it', () => {
    expect(toolTitle(tool('Write', { file_path: '/w/hello.txt' }, 'error'), false, t)).toBe(
      '沒有建立 hello.txt',
    );
    expect(toolTitle(tool('Edit', { file_path: '/w/a.rs' }, 'error'), false, t)).toBe(
      '沒有編輯 a.rs',
    );
    expect(toolTitle(tool('Read', { file_path: '/a/zoom.png' }, 'error'), false, t)).toBe(
      '沒有讀取 zoom.png',
    );
    // A command that failed still ran; a stopped write keeps its usual words.
    expect(toolTitle(tool('Bash', { command: 'ls' }, 'error'), false, t)).toBe('執行了 ls');
    expect(toolTitle(tool('Write', { file_path: '/w/hello.txt' }, 'stopped'), false, t)).toBe(
      '建立了 hello.txt',
    );
  });

  it('names a failed file in a group by what did not happen', () => {
    const tools = [
      tool('Read', { file_path: '/x/one.ts' }, 'error'),
      tool('Grep', { pattern: 'a' }),
    ];
    expect(summarizeTools(tools, t)).toBe('沒有讀取 one.ts、搜尋了 1 次（1 個失敗）');
  });

  it('says the same in English', async () => {
    await i18n.changeLanguage('en');
    try {
      expect(toolTitle(tool('Write', { file_path: '/w/hello.txt' }, 'error'), false, t)).toBe(
        'Didn’t create hello.txt',
      );
      const tools = [
        tool('Grep', { pattern: 'a' }),
        tool('Edit', { file_path: '/w/a.rs' }, 'error'),
      ];
      expect(summarizeTools(tools, t)).toBe('Searched 1 time, didn’t edit a.rs (1 failed)');
    } finally {
      await i18n.changeLanguage('zh-TW');
    }
  });

  it('does not count a stopped call as a failure', () => {
    const tools = [tool('Bash', { command: 'a' }, 'stopped'), tool('Bash', { command: 'b' })];
    expect(summarizeTools(tools, t)).toBe('執行了 2 個指令');
  });

  it('folds what does not fit into the rest', () => {
    const tools = [
      tool('Bash', { command: 'a' }),
      tool('Grep', { pattern: 'b' }),
      tool('WebFetch', { url: 'https://a.b' }),
      tool('Glob', { pattern: 'c' }),
      tool('Skill', { skill: 'd' }),
      tool('Other', {}),
    ];
    expect(summarizeTools(tools, t)).toBe(
      '執行了 1 個指令、搜尋了 2 次、查詢了 1 次網路，以及其他 2 個動作',
    );
  });
});

describe('entering and leaving a worktree', () => {
  beforeAll(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('says what Claude is doing while the call runs', () => {
    expect(toolTitle(tool('EnterWorktree', { name: 'fix-login' }, 'running'), true, t)).toBe(
      '正在進入 worktree…',
    );
    expect(toolTitle(tool('ExitWorktree', { action: 'keep' }, 'running'), true, t)).toBe(
      '正在離開 worktree…',
    );
  });

  it('leaves a call that failed an ordinary one', () => {
    expect(toolTitle(tool('EnterWorktree', { name: 'fix-login' }, 'error'), false, t)).toBe(
      '使用了 EnterWorktree',
    );
    expect(
      summarizeTools([tool('EnterWorktree', {}, 'error'), tool('Bash', { command: 'a' })], t),
    ).toBe('使用了 1 個工具、執行了 1 個指令（1 個失敗）');
  });
});

describe('a call the worktree’s isolation refused', () => {
  const refused = (name: string, input: unknown): ToolItem => ({
    ...tool(name, input, 'error'),
    output: 'The path is isolated in the worktree.',
    blocked: 'worktree',
  });

  beforeAll(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('is not counted among what a group did, nor among its failed calls', () => {
    const tools = [
      tool('Bash', { command: 'a' }),
      refused('Bash', { command: 'git -C /main status' }),
      tool('Bash', { command: 'c' }, 'error'),
    ];
    expect(summarizeTools(tools, t)).toBe('執行了 2 個指令（1 個失敗）');
    // What is left is a single call, told in its own words.
    expect(summarizeTools(tools.slice(0, 2), t)).toBe('執行了 a');
  });

  it('gives the reason as the line when nothing in the group got through', () => {
    const edit = refused('Edit', { file_path: '/main/a.rs', old_string: 'x', new_string: 'y' });
    const words = '這段對話在 worktree 裡，不能改主要資料夾的檔案';
    expect(summarizeTools([edit], t)).toBe(words);
    expect(summarizeTools([edit, refused('Write', { file_path: '/main/b.rs' })], t)).toBe(words);
    expect(isAllRefused([edit])).toBe(true);
    expect(isAllRefused([edit, tool('Read', { file_path: '/w/a.rs' })])).toBe(false);
    expect(isAllRefused([])).toBe(false);
  });

  it('changed no file, whatever it was asked to change', () => {
    const edit = refused('Edit', { file_path: '/main/a.rs', old_string: 'x', new_string: 'y\nz' });
    expect(groupDiffStats([edit])).toBeNull();
    expect(groupDiffStats([edit, tool('Write', { content: 'a\n' })])).toEqual({
      added: 1,
      removed: 0,
    });
  });
});

describe('edits', () => {
  it('reads a change from an edit and a new file', () => {
    expect(
      inputDiff('Edit', { file_path: '/a', old_string: 'x\n', new_string: 'y\n' })?.stats,
    ).toEqual({ added: 1, removed: 1 });
    expect(inputDiff('Write', { file_path: '/a', content: 'one\ntwo\n' })?.stats).toEqual({
      added: 2,
      removed: 0,
    });
    expect(inputDiff('Bash', { command: 'x' })).toBeNull();
  });

  it('adds up a group, and has nothing to say without edits', () => {
    expect(
      groupDiffStats([
        tool('Write', { content: 'a\n' }),
        tool('Edit', { old_string: 'b', new_string: 'c\nd' }),
      ]),
    ).toEqual({ added: 3, removed: 1 });
    expect(groupDiffStats([tool('Bash', { command: 'x' })])).toBeNull();
  });
});

describe('parameters', () => {
  it('tells sentences from code', () => {
    const rows = paramRows({ description: 'Run the tests now', command: 'cargo test | head' });
    expect(rows.map((row) => row.isProse)).toEqual([true, false]);
  });

  it('prefers the one field a permission is about', () => {
    expect(permissionDetail({ command: 'ls', description: 'x' })).toBe('ls');
    expect(permissionDetail({ other: 1 })).toContain('"other": 1');
    expect(permissionDetail(null)).toBeNull();
  });

  it('gives a permission card the whole input: the plugin bounds it, the card scrolls', () => {
    const long = { query: 'x'.repeat(5000) };
    expect(permissionDetail(long)).toBe(JSON.stringify(long, null, 2));
  });
});
