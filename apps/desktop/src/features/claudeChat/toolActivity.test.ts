import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { ToolItem } from './chatModel';
import {
  inputDiff,
  isAllRefused,
  isFailed,
  paramRows,
  permissionDetail,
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

  it('says the same in English', async () => {
    await i18n.changeLanguage('en');
    try {
      expect(toolTitle(tool('Write', { file_path: '/w/hello.txt' }, 'error'), false, t)).toBe(
        'Didn’t create hello.txt',
      );
    } finally {
      await i18n.changeLanguage('zh-TW');
    }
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
  });
});

describe('a call the worktree’s isolation refused', () => {
  const refused = (name: string, input: unknown): ToolItem => ({
    ...tool(name, input, 'error'),
    output: 'The path is isolated in the worktree.',
    blocked: 'worktree',
  });

  it('is no failure, and stands alone only when nothing beside it got through', () => {
    const edit = refused('Edit', { file_path: '/main/a.rs', old_string: 'x', new_string: 'y' });
    expect(isFailed(edit)).toBe(false);
    expect(isAllRefused([edit, refused('Write', { file_path: '/main/b.rs' })])).toBe(true);
    expect(isAllRefused([edit, tool('Read', { file_path: '/w/a.rs' })])).toBe(false);
    expect(isAllRefused([])).toBe(false);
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
