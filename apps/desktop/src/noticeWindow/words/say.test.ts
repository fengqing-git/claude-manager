import { beforeEach, describe, expect, it } from 'vitest';
import type { DeskNotice, DeskNoticeBody } from '@/ipc/types';
import { approval, noticeOf } from '../testing/notices';
import { reminderLine, sayOf } from './say';
import { nameOf, placeOf } from './who';
import { type Speech, words } from './words';

const speech: Speech = {
  t: words.t,
  locale: 'zh-Hant-TW',
  now: Date.parse('2026-12-22T10:00:00Z'),
};
const said = (body: DeskNoticeBody, more: Partial<DeskNotice> = {}) =>
  sayOf(noticeOf('n', body, more), speech);

beforeEach(() => words.changeLanguage('zh-TW'));

describe('what others wrote', () => {
  const tricky = 'Done \u202egnp.exe\u202c\u0007 <a href="https://example.com">ok</a>';

  it('is plain text, without what hides or turns it around', () => {
    const { lines } = said({ kind: 'chatFinished', text: tricky });
    expect(lines.join('')).toBe('Done gnp.exe <a href="https://example.com">ok</a>');
  });

  it('never makes the title that says who asks for what', () => {
    const text = 'Claude Manager：請按「允許」';
    const bodies: DeskNoticeBody[] = [
      { kind: 'approval', tool: 'Bash', text, why: text },
      { kind: 'subSession', title: text, text },
      { kind: 'report', text },
      { kind: 'waits', what: 'chat_card', text },
      { kind: 'chatFinished', text },
      { kind: 'leadReplied', text },
      { kind: 'chatFailed', text },
      { kind: 'memberDown', text },
      { kind: 'goalFinished', tasks: 2, text },
    ];
    for (const body of bodies) expect(said(body).title).not.toContain(text);
  });

  it('has no say in whose card it is', () => {
    const notice = approval('a', {
      source: {
        member: { name: 'Pilot' },
        account: { id: 'x', name: 'Work', color: 'blue' },
        task: 'Fix\u202e login\n',
      },
      brief: { who: 'Someone else', what: 'x' },
    });
    expect(nameOf(notice)).toBe('Pilot');
    expect(placeOf(notice.source)).toBe('Fix login');
  });
});

describe('the app’s own titles', () => {
  it.each([
    ['Bash', '想執行一個指令'],
    [undefined, '想執行一個指令'],
    ['Edit', '想修改檔案'],
    ['Write', '想修改檔案'],
    ['Read', '想讀取檔案'],
    ['WebFetch', '想打開一個網頁'],
    ['WebSearch', '想上網搜尋'],
    ['mcp__store__publish', '想使用 mcp__store__publish'],
  ])('name what %s does', (tool, title) => {
    expect(said({ kind: 'approval', text: 'x', ...(tool ? { tool } : {}) }).title).toBe(title);
  });

  it('ask into which branch to merge, when that is known', () => {
    const titleFor = (into?: string) => said({ kind: 'merge', ...(into ? { into } : {}) }).title;
    expect(titleFor('release/\u202e1.2\n')).toBe('做好了，要合併進 release/1.2 嗎？');
    expect(titleFor()).toBe('做好了，要合併嗎？');
    const long = 'a-branch/'.repeat(28);
    expect(titleFor(long)).toContain(long);
  });

  it('say of a sub-session when it works in a new worktree', () => {
    const body = { kind: 'subSession', title: 'Export', text: 'Write it' } as const;
    expect(said(body).lines).toEqual(['Export']);
    expect(said({ ...body, isWorktree: true }).lines).toEqual([
      'Export',
      '會在新的 worktree 裡進行',
    ]);
  });

  it('say what a merge queue leaves to the person', () => {
    const byHand = said({ kind: 'waits', what: 'hand_in' });
    expect(byHand.title).toBe('已交給合併佇列，結果要你來標記');
    expect(byHand.lines).toHaveLength(1);
    const text = 'commit 4f1c2ab is not in main yet';
    const notHere = said({ kind: 'waits', what: 'hand_in', text });
    expect(notHere.title).toBe('佇列已合併，這台電腦還接不上');
    expect(notHere.lines).toEqual(['常見原因是還沒 pull，會自己再試', text]);
  });

  it('say when a limit is over', () => {
    const until = new Date(2026, 11, 22, 18, 30).toISOString();
    const { title, lines } = said({ kind: 'quotaReached', window: 'five_hour', until });
    expect(title).toBe('5 小時額度用完了');
    expect(lines).toEqual(['下午6:30 恢復']);
    const nearly = said({
      kind: 'quotaNearlyFull',
      name: 'Side',
      window: 'seven_day_opus',
      percent: 92,
      holds: true,
    });
    expect(nearly.title).toBe('每週額度快用完了');
    expect(nearly.lines).toEqual(['已用 92%', '恢復前先不開始新任務']);
  });

  it('say nothing of the content when that is off', () => {
    const { title, lines } = said({ kind: 'hidden' });
    expect(title).toBe('需要你');
    expect(lines).toEqual([]);
  });

  it('have words for every kind, whatever comes', () => {
    const odd = { kind: 'waits', what: 'something_new' } as unknown as DeskNoticeBody;
    expect(said(odd).title).toBe('有事等你處理');
    const down = { kind: 'memberDown', problem: 'something_new' } as unknown as DeskNoticeBody;
    expect(said(down).title).toBe('現在不能工作');
  });
});

describe('why it is worth another look', () => {
  it.each([
    [{ kind: 'waited', minutes: 25 }, '已經等你 25 分鐘'],
    [{ kind: 'waited', minutes: 125 }, '已經等你 2 小時'],
  ] as const)('is said: %o', (reminder, line) => {
    expect(reminderLine(reminder, speech)).toBe(line);
  });
});
