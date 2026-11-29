import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { ToolItem } from '../chatModel';
import { refusalSentence, refusalWords } from './refusal';

const t = i18n.getFixedT('zh-TW');

function refused(tool: string, input: unknown, error: string): ToolItem {
  return {
    kind: 'tool',
    id: tool,
    tool: `mcp__team__${tool}`,
    input,
    state: 'error',
    output: JSON.stringify({ error }),
  };
}

const titles: Record<string, string> = { 'T-0035': '報表', 'T-0040': '登入頁', 'T-0012': '首頁' };
const known = (job: string) => (titles[job] ? { title: titles[job] } : null);

describe('a refused work-order call', () => {
  it('says why in one sentence when the reason is one the app knows', () => {
    expect(
      refusalSentence(
        refused(
          'move_task',
          { job: 'T-0035', priority: 'urgent' },
          'invalid_request: only a waiting task can be moved',
        ),
        t,
        { known },
      ),
    ).toBe('「報表」已經開始，不能再調整順序');
    expect(
      refusalSentence(
        refused('accept', { job: 'T-0040' }, 'cannot accept a task that is queued'),
        t,
        { known },
      ),
    ).toBe('「登入頁」現在是「待完成」，這一步沒有執行');
    expect(
      refusalSentence(
        refused('get_task', { job: 'T-0099' }, 'there is no task T-0099 for this account'),
        t,
        { known },
      ),
    ).toBe('找不到這個任務，可能已經刪除');
  });

  it('never names a task by its number, even one the list does not know', () => {
    const item = refused(
      'move_task',
      { job: 'T-0077', priority: 'urgent' },
      'invalid_request: only a waiting task can be moved',
    );
    expect(refusalSentence(item, t)).toBe('一個任務已經開始，不能再調整順序');
    expect(refusalSentence(item, i18n.getFixedT('en'))).toBe(
      'Can’t move a task in the queue: it has already started',
    );
  });

  it('says which tasks can go to someone else when handing one on is refused', () => {
    expect(
      refusalSentence(
        refused(
          'reassign',
          { job: 'T-0012' },
          'invalid_request: only a task that waits, paused or failed can go to someone else',
        ),
        t,
        { known },
      ),
    ).toBe('「首頁」現在不能換人做：只有等待中、已暫停或失敗的任務可以換人');
  });

  it('says a task tried again twice needs its cause found first', () => {
    const item = refused(
      'retry',
      { job: 'T-0012' },
      'invalid_request: you tried this task again twice already and it still did not report; \
tell the user why it keeps stopping rather than trying again',
    );
    expect(refusalSentence(item, t, { known })).toBe(
      '已經讓「首頁」連續再試兩次，還是沒有回報，請先查明原因',
    );
    const other = refused('retry', { job: 'T-0012' }, 'the task is still running');
    expect(refusalSentence(other, t, { known })).toBe('沒能讓「首頁」再試一次');
  });

  it('names every task of a refused accept of several', () => {
    const item = refused('accept', { jobs: ['T-0035', 'T-0040'] }, 'admin_required: nope');
    expect(refusalSentence(item, t, { known })).toBe('「報表」、「登入頁」沒有驗收通過');
  });

  it('else says what did not happen, and keeps the daemon’s words for the details', () => {
    const item = refused(
      'move_task',
      { job: 'T-0035', priority: 'high' },
      'something new went wrong',
    );
    expect(refusalSentence(item, t, { known })).toBe('沒能把「報表」調到「高」');
    expect(refusalWords(item.output)).toBe('something new went wrong');
    expect(refusalWords('{"error":"invalid_request: only a waiting task can be moved"}')).toBe(
      'only a waiting task can be moved',
    );
  });
});
