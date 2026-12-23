import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { ToolItem } from '../chatModel';
import { splitStretches } from '../runs/stretches';
import { innerTitle, stretchCount, stretchDetail, stretchTitle } from '../runs/stretchWords';
import { toolTitle } from '../toolActivity';

const t = i18n.t.bind(i18n);
let calls = 0;

function board(input: object, patch: Partial<ToolItem> = {}): ToolItem {
  calls += 1;
  const id = `call-${calls}`;
  return {
    kind: 'tool',
    id,
    tool: 'mcp__task__board',
    input,
    output: '',
    state: 'done',
    ...patch,
  };
}

const reached = (...names: string[]) => ({
  output: JSON.stringify({ posted: 'p1', reached: names.map((to) => ({ to })) }),
});
const read = board({ op: 'read' });
const asked = board({ op: 'post', kind: 'question', to: ['t00003'], text: 'x' }, reached('後端'));

function line(...tools: ToolItem[]) {
  const [first, ...others] = splitStretches(tools);
  if (first?.kind !== 'stretch' || others.length > 0) throw new Error('not one line');
  return first;
}

describe('a member on the board', () => {
  beforeAll(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('says whether it read the board or wrote on it, and to whom', () => {
    const title = (tool: ToolItem) => toolTitle(tool, false, t);
    expect(title(read)).toBe('看了討論板');
    expect(title(board({ op: 'peers' }))).toBe('看了討論板');
    expect(title(asked)).toBe('在討論板問了「後端」');
    expect(title(board({ op: 'post', kind: 'answer', thread: 'h1abc', text: 'x' }))).toBe(
      '在討論板回覆了',
    );
    expect(title(board({ op: 'post', kind: 'warning', text: 'x' }, reached('前端')))).toBe(
      '在討論板提醒了 1 個任務',
    );
    expect(title(board({ op: 'post', kind: 'claim', paths: ['src'] }))).toBe(
      '在討論板認領了要改的檔案',
    );
  });

  it('knows 駕駛員 among those a post reached, who is no task', () => {
    const title = (kind: string, to: string[], ...names: string[]) =>
      toolTitle(board({ op: 'post', kind, to, text: 'x' }, reached(...names)), false, t);
    expect(title('question', ['lead'], 'pilot')).toBe('在討論板問了「駕駛員」');
    // The one asked has stopped: the daemon names it too, and the question went to 駕駛員.
    expect(title('question', ['t00003'], '後端', 'pilot')).toBe('在討論板問了「駕駛員」');
    expect(title('warning', ['lead', 't00003'], '後端', 'pilot')).toBe('在討論板提醒了 1 個任務');
    expect(title('warning', ['lead'], 'pilot')).toBe('在討論板發了警示');
  });

  it('says so of one under way, and never that one that sent nothing did', () => {
    const claiming = board({ op: 'post', kind: 'claim', paths: ['src'] }, { state: 'running' });
    expect(toolTitle(claiming, true, t)).toBe('正在討論板認領檔案');
    const refused = board({ op: 'post', kind: 'answer', text: 'x' }, { state: 'error' });
    expect(toolTitle(refused, false, t)).toBe('沒有成功：討論板的操作');
    const again = board({ op: 'post', kind: 'warning', text: 'x' }, { output: '{"posted":false}' });
    expect(toolTitle(again, false, t)).toBe('同樣的話 30 分鐘內貼過，沒有再送');
  });

  it('shares one line that tells both, what a teammate got first', () => {
    const both = line(read, asked, board({ op: 'read' }));
    expect(stretchTitle(both, t)).toBe('在討論板問了「後端」、看了討論板');
    expect(stretchCount(both, t)).toBe('3 次');
    expect([0, 1].map((at) => innerTitle(both, at, t))).toEqual([
      '看了討論板',
      '在討論板問了「後端」',
    ]);
    const running = line(asked, board({ op: 'read' }, { state: 'running' }));
    expect(stretchDetail(running, t).text).toBe('正在看討論板');
  });

  it('leaves the member’s other tools as they were', () => {
    const note = board({ text: '改好了' }, { tool: 'mcp__task__note' });
    expect(toolTitle(note, false, t)).toBe('使用了 task · note');
    expect(stretchTitle(line(note, { ...note, id: 'other' }), t)).toBe('使用了 task · note');
  });
});
