import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { crewIds, goalIds } from '@/ipc/mock/crew';
import { leadChatsOf } from '@/ipc/mock/crew/leadChats';
import type { CrewTask } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from './CrewPage';
import { crewMock, findLead, findRail, findTask, rowOf, unfoldRail } from './crewTestKit';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  dispose?.();
  dispose = null;
});

function open(path = '/team', prepare?: (crew: ReturnType<typeof crewMock>['crew']) => void) {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  prepare?.(crew);
  const rendered = renderWithProviders(<CrewPage />, { path, route: '/team', connection });
  const call = rendered.connection.client;
  return { ...rendered, crew, client: call };
}

const boxOf = (view: HTMLElement, name: RegExp) => within(view).findByRole('textbox', { name });

describe('a message to a task', () => {
  it.each<[string, string, Partial<CrewTask> | null, string, string]>([
    ['reads while it works', 't00003', null, '它下一步就會讀到', '已送出，後端下一步會讀'],
    [
      'cannot read while it works',
      't00003',
      { input: { isLive: false, canContinue: true } },
      '這一輪結束後讀',
      '已送出，這一輪結束後讀',
    ],
    ['stopped', 't00005', null, '送出就接著做', '文件現在接著做'],
    ['is done', 't00006', null, '送出就接著做', '後端現在接著做'],
    ['waits', 't00007', null, '開始時一起給它', '已記下，開始時一起給測試'],
    ['is closed', 't00013', null, '送出就接著做', '後端現在接著做'],
  ])('says when one that %s reads it, then what happened', async (_, id, patch, hint, receipt) => {
    const { user } = open(`/team?task=${id}`, (crew) => patch && crew.changeTask(id, patch));
    const view = await screen.findByRole('region', { name: /^任務：/ });
    const box = await boxOf(view, /^傳話給/);
    expect(view).toHaveTextContent(hint);
    await user.type(box, '先把 main 合進來{Enter}');
    await waitFor(() => expect(view).toHaveTextContent(receipt));
    expect(box).toHaveValue('');
    expect(box).toHaveFocus();
  });

  it('can interrupt it at once', async () => {
    const { user } = open('/team?task=t00003');
    const view = await findTask('登入狀態與權杖更新');
    await user.type(await boxOf(view, /^傳話給/), '停，先別改');
    await user.click(within(view).getByRole('button', { name: '其他送法' }));
    await user.click(await screen.findByRole('menuitem', { name: /^立刻打斷/ }));
    await waitFor(() => expect(view).toHaveTextContent('已打斷，後端現在就讀'));
  });

  it('stops it from the box with nothing written, and goes on from there', async () => {
    const { user } = open('/team?task=t00003');
    const view = await findTask('登入狀態與權杖更新');
    await boxOf(view, /^傳話給/);
    const stops = within(view).getAllByRole('button', { name: '停下' });
    expect(stops).toHaveLength(2);
    await user.click(stops[1] as HTMLElement);
    await waitFor(() => expect(view).toHaveTextContent('你停下的'));
    await user.click(within(view).getByRole('button', { name: '繼續' }));
    await waitFor(() => expect(view).toHaveTextContent('準備中'));
  });
});

describe('a question', () => {
  it('is answered by one press of its option', async () => {
    const { user, client } = open('/team?task=t00001');
    const view = await findTask('忘記密碼流程');
    const card = await within(view).findByRole('region', { name: '等你回答' });
    expect(card).toHaveTextContent('重設連結要寄信還是用簡訊？');
    await user.click(within(card).getByRole('button', { name: '簡訊' }));
    await waitFor(() =>
      expect(within(view).queryByRole('region', { name: '等你回答' })).toBeNull(),
    );
    const { task } = await client.call('crew.taskDetail', { task: 't00001' });
    expect(task.state).toBe('working');
  });

  it('is answered in the box, which says so', async () => {
    const { user, client } = open('/team?task=t00001');
    const view = await findTask('忘記密碼流程');
    const box = await boxOf(view, /^回答前端的問題/);
    expect(view).toHaveTextContent('回答後接著做');
    await user.type(box, '先寄信{Enter}');
    await waitFor(async () => {
      const { task } = await client.call('crew.taskDetail', { task: 't00001' });
      expect(task.state).toBe('working');
    });
  });

  it('for 駕駛員 only waits, until the person steps in', async () => {
    const { user } = open('/team?task=t00004', (crew) =>
      crew.changeTask('t00004', {
        state: 'asking',
        next: 'lead',
        question: {
          id: 'q9',
          text: '先做哪一家？',
          options: ['Google', 'Apple'],
          to: 'lead',
          at: new Date().toISOString(),
        },
      }),
    );
    const view = await findTask('第三方登入');
    const card = await within(view).findByRole('region', { name: '在等駕駛員回答' });
    expect(within(card).queryByRole('button', { name: 'Google' })).toBeNull();
    expect(await boxOf(view, /^傳話給後端/)).toBeInTheDocument();
    await user.click(within(card).getByRole('button', { name: '我來回答' }));
    expect(await boxOf(view, /^回答後端的問題/)).toHaveFocus();
    await user.click(within(card).getByRole('button', { name: 'Google' }));
    await waitFor(() => expect(view).toHaveTextContent('準備中'));
  });
});

describe('taking a task in', () => {
  it('merges it, says so, and it leaves the open ones', async () => {
    const { user } = open('/team?task=t00006');
    const view = await findTask('登入失敗次數限制');
    await user.click(within(view).getByRole('button', { name: '合併' }));
    expect(await screen.findByText('已合併「登入失敗次數限制」')).toBeInTheDocument();
    await waitFor(() => expect(view).toHaveTextContent('已合併'));
    expect(within(view).queryByRole('toolbar', { name: '任務動作' })).toBeNull();
    await user.click(within(view).getByRole('button', { name: '任務' }));
    expect(rowOf(await findRail(), 't00006')).toBeNull();
  });

  it('says what a merge left behind', async () => {
    const { user } = open('/team?task=t00002', (one) =>
      one.changeTask('t00002', { state: 'done', next: 'lead', outcome: 'succeeded' }),
    );
    const view = await findTask('登入頁表單樣式');
    await user.click(await within(view).findByRole('button', { name: '合併' }));
    expect(await screen.findByText('已合併「登入頁表單樣式」')).toBeInTheDocument();
    expect(screen.getByText(/^沒提交的修改已提交到分支/)).toBeInTheDocument();
  });

  it('says a conflict with its files, and forgets it once the task goes on', async () => {
    const { user, crew } = open('/team?task=t00003', (one) =>
      one.changeTask('t00003', { state: 'done', next: 'lead', outcome: 'succeeded' }),
    );
    const view = await findTask('登入狀態與權杖更新');
    await user.click(await within(view).findByRole('button', { name: '合併' }));
    const problem = await within(view).findByRole('alert');
    expect(problem).toHaveTextContent('合併衝突');
    expect(problem).toHaveTextContent('src/auth/session.rs');
    act(() => {
      crew.changeTask('t00003', { state: 'working', next: 'member' });
    });
    await waitFor(() => expect(within(view).queryByRole('alert')).toBeNull());
  });

  it('asks before it discards', async () => {
    const { user, client } = open('/team?task=t00006');
    const view = await findTask('登入失敗次數限制');
    await user.click(within(view).getByRole('button', { name: '關閉' }));
    await user.click(await screen.findByRole('menuitem', { name: /^丟掉/ }));
    const dialog = await screen.findByRole('alertdialog', { name: '丟掉「登入失敗次數限制」？' });
    expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus();
    const before = await client.call('crew.taskDetail', { task: 't00006' });
    expect(before.task.state).toBe('done');
    await user.click(within(dialog).getByRole('button', { name: '丟掉' }));
    await waitFor(async () => {
      const { task } = await client.call('crew.taskDetail', { task: 't00006' });
      expect(task.closed?.how).toBe('discarded');
    });
  });

  it('shows the report and the files it changed', async () => {
    const { user } = open('/team?task=t00006');
    const view = await findTask('登入失敗次數限制');
    const head = await within(view).findByRole('button', { name: /^做完了/ });
    expect(head).toHaveTextContent('4 個檔案，加 190 行，減 8 行');
    await user.click(head);
    const files = await within(view).findByRole('list', { name: '變更的檔案' });
    expect(files).toHaveTextContent('src/auth/session.rs+120−8');
  });
});

describe('the box under 駕駛員’s conversation', () => {
  it('lists the members before the files and puts 「@名稱」 in', async () => {
    const { user } = open();
    const lead = await findLead();
    const box = await boxOf(lead, /^跟駕駛員說話/);
    await user.type(box, '@');
    const list = await screen.findByRole('listbox');
    const groups = within(list)
      .getAllByRole('group')
      .map((group) => group.getAttribute('aria-label'));
    expect(groups).toEqual(['成員', '檔案']);
    const members = within(within(list).getByRole('group', { name: '成員' })).getAllByRole(
      'option',
    );
    expect(members.map((option) => option.textContent)).toEqual([
      '後端 Codex · 正在做 2/4',
      '前端 Personal · 正在做 1/2',
      // Rests end 100 minutes from now: after midnight late in the evening, so with the weekday.
      expect.stringMatching(/^介面設計 Work · 休息到 (週. )?\d{2}:\d{2}$/),
      expect.stringMatching(/^測試 Antigravity · 休息到 (週. )?\d{2}:\d{2}$/),
      '調研 Gemini · 有空',
      expect.stringMatching(/已暫停$/),
    ]);
    await user.keyboard('{ArrowDown}{Enter}');
    expect(box).toHaveValue('@前端 ');
  });

  it('stops 駕駛員 with the goal’s tasks, and its toast lets them go on', async () => {
    const { user, client, crew } = open();
    const lead = await findLead();
    const box = await boxOf(lead, /^跟駕駛員說話/);
    await waitFor(() => expect(box).toBeEnabled());
    expect(within(lead).queryByRole('button', { name: /一起停/ })).toBeNull();
    await user.type(box, '再補一個測試{Enter}');
    // The turn goes on until it is stopped: by itself it may be over before the click comes.
    const { session = '' } = crew.goal(goalIds.signIn);
    act(() => leadChatsOf(crew.runtime).keepBusy(session, 'held'));
    const stop = await within(lead).findByRole('button', { name: '連同 9 個任務一起停' });
    await user.click(stop);
    expect(await screen.findByText('已停下駕駛員和 9 個任務')).toBeInTheDocument();
    await waitFor(() => expect(within(lead).queryByRole('button', { name: /一起停/ })).toBeNull());
    const { task } = await client.call('crew.taskDetail', { task: 't00002' });
    expect(task.stop?.reason).toBe('by_you');
    const toasts = screen.getByRole('region', { name: '通知' });
    await user.click(within(toasts).getByRole('button', { name: '繼續' }));
    await waitFor(async () => {
      const now = await client.call('crew.taskDetail', { task: 't00002' });
      expect(now.task.state).toBe('working');
    });
  });
});

describe('where a goal’s branch stands', () => {
  it('says how much is not on the work branch, and lands it from the goal’s menu only', async () => {
    const { user } = open();
    const lead = await findLead();
    expect(lead).toHaveTextContent('6 個提交還沒合進 main');
    // 駕駛員 lands it: the line offers nothing.
    expect(within(lead).queryByRole('button', { name: '合進 main' })).toBeNull();
    await user.click(within(lead).getByRole('button', { name: '目標選項' }));
    await user.click(await screen.findByRole('menuitem', { name: '合進 main' }));
    await waitFor(() => expect(lead).toHaveTextContent(/已合進 main ·/));
  });

  it('says what only the person can do', async () => {
    open('/team?goal=o2scrl');
    const status = await screen.findByText('List.tsx 有你還沒提交的修改，先提交或收起');
    expect(status).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '再合一次' })).toBeInTheDocument();
  });

  it('says it no more once the person ignores it, and still lands from the menu', async () => {
    const { user, crew } = open('/team?goal=o2scrl');
    const lead = await findLead('桌面版捲動卡頓');
    const words = 'List.tsx 有你還沒提交的修改，先提交或收起';
    expect(await within(lead).findByText(words)).toBeInTheDocument();
    const ignore = within(lead).getByRole('button', { name: '忽略這則合併提示' });
    await user.tab();
    act(() => ignore.focus());
    expect(await screen.findByRole('tooltip')).toHaveTextContent('直到有新提交或原因變了');
    expect(ignore).toHaveAccessibleDescription('不再提醒，直到有新提交或原因變了');
    await user.keyboard('{Enter}');
    await waitFor(() => expect(within(lead).queryByText(words)).toBeNull());
    expect(crew.goal('o2scrl').landing?.dismissed?.problem).toBe('dirty');
    expect(within(lead).queryByRole('button', { name: '再合一次' })).toBeNull();
    await waitFor(() => expect(within(lead).getByRole('textbox')).toHaveFocus());
    await user.click(within(lead).getByRole('button', { name: '目標選項' }));
    await user.click(await screen.findByRole('menuitem', { name: '合進 main' }));
    await waitFor(() => expect(lead).toHaveTextContent(/已合進 main ·/));
  });

  it('says what else is in the way after that', async () => {
    const { user, crew } = open('/team?goal=o2scrl');
    await user.click(await screen.findByRole('button', { name: /^忽略/ }));
    await waitFor(() => expect(screen.queryByRole('button', { name: /^忽略/ })).toBeNull());
    act(() => {
      const goal = crew.goal('o2scrl');
      goal.landing = { state: 'blocked', into: 'main', ahead: 3, problem: 'conflict' };
      crew.changedGoal(goal);
    });
    expect(await screen.findByText('和 main 衝突，跟駕駛員說怎麼處理')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /^忽略/ })).toBeInTheDocument();
  });

  it('asks for a yes that cannot be ignored', async () => {
    open('/team?goal=o2scrl', (crew) => {
      const { landing } = crew.goal('o2scrl');
      if (landing) landing.problem = 'ask_first';
    });
    expect(await screen.findByRole('button', { name: '合進 main' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^忽略/ })).toBeNull();
  });

  const handsIn = (crew: ReturnType<typeof crewMock>['crew']) => {
    crew.project(crewIds.app).handIn = { command: 'scripts/submit.sh' };
  };

  it('offers no landing in the menu where the project hands its work in', async () => {
    const { user } = open('/team', handsIn);
    const lead = await findLead();
    await user.click(within(lead).getByRole('button', { name: '目標選項' }));
    expect(await screen.findByRole('menuitem', { name: '封存這個目標' })).toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: '合進 main' })).toBeNull();
  });

  it('says only how far the branch is ahead there, with nothing to press', async () => {
    open('/team?goal=o2scrl', handsIn);
    expect(await screen.findByText('3 個提交還沒合進 main')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '再合一次' })).toBeNull();
  });
});

describe('駕駛員’s calls', () => {
  it('read as cards in plain words, whose tasks open at the side', async () => {
    const { user } = open();
    const lead = await findLead();
    expect(await within(lead).findByText('已派出 5 個任務')).toBeInTheDocument();
    expect(within(lead).getByText('已收下並合併 2 個任務')).toBeInTheDocument();
    expect(within(lead).getByText('合併衝突')).toBeInTheDocument();
    expect(within(lead).getByText('src/auth/token.rs')).toBeInTheDocument();
    // What a merge left behind, under what it took in; as the daemon said it on request.
    const note = within(lead).getByText(
      '看起來像機密的檔案沒有提交，留在原處：.env.local、certs/dev.pem',
    );
    await user.click(within(note).getByRole('button', { name: '原文' }));
    expect(note).toHaveTextContent('new files that look like secrets (.env.local, certs/dev.pem)');
    expect(within(lead).getByText('已調整要等什麼')).toBeInTheDocument();
    expect(
      await within(lead).findByText('等「登入頁表單樣式」、「登入狀態與權杖更新」，排到最前面'),
    ).toBeInTheDocument();
    expect(within(lead).getByText('問題已回答')).toBeInTheDocument();
    expect(lead).not.toHaveTextContent(/mcp__/);
    await user.click(
      within(lead).getAllByRole('button', { name: '打開「登入頁表單樣式」' })[0] as HTMLElement,
    );
    expect(await findTask('登入頁表單樣式')).toHaveAttribute('data-at', 'side');
  });

  it('keep naming a task once it is closed, here or before', async () => {
    const { crew } = open('/team', (each) =>
      each.changeTask('t00002', { state: 'closed', next: 'nobody' }),
    );
    const lead = await findLead();
    const sent = '傳話給「登入狀態與權杖更新」';
    expect(await within(lead).findByText(sent)).toBeInTheDocument();
    // Closed before the page opened: read from the closed ones.
    const waits = '等「登入頁表單樣式」、「登入狀態與權杖更新」，排到最前面';
    expect(await within(lead).findByText(waits)).toBeInTheDocument();
    act(() => {
      crew.changeTask('t00003', { state: 'closed', next: 'nobody' });
    });
    await waitFor(async () => expect(rowOf(await findRail(), 't00003')).toBeNull());
    expect(within(lead).getByText(sent)).toBeInTheDocument();
    expect(lead).not.toHaveTextContent('一個任務');
  });

  it('keep the daemon’s news a quiet line, in the person’s language with the original a press away', async () => {
    const { user } = open();
    const lead = await findLead();
    const news = await within(lead).findByRole('button', { name: '任務有新消息' });
    expect(lead).not.toHaveTextContent('[Crew update]');
    await user.click(news);
    expect(within(lead).getByText('前端對「忘記密碼流程」有個問題')).toBeVisible();
    expect(within(lead).getByText('重設密碼要寄信還是簡訊？')).toBeVisible();
    expect(within(lead).getByText('後端回報「登入失敗次數限制」完成了')).toBeVisible();
    expect(within(lead).getByText('連續失敗 5 次鎖 15 分鐘，測試 12 項通過。')).toBeVisible();
    expect(lead).not.toHaveTextContent('asks about');
    const row = news.closest('[data-item-id]') as HTMLElement;
    const original = within(row).getByRole('button', { name: '原文' });
    expect(original).toHaveAttribute('aria-pressed', 'false');
    await user.click(original);
    expect(original).toHaveAttribute('aria-pressed', 'true');
    expect(lead).toHaveTextContent('前端 asks about “忘記密碼流程”:');
    expect(lead).not.toHaveTextContent('(t00001)');
    expect(lead).not.toHaveTextContent('Next: ');
  });
});

describe('pausing all work', () => {
  it('says so in a line under the header, with the way back', async () => {
    const { user } = open();
    await findRail();
    await user.click(await screen.findByRole('button', { name: '全部暫停，3 個任務進行中' }));
    expect(await screen.findByText(/^進度已保留/)).toBeInTheDocument();
    const rail = await findRail();
    await unfoldRail(rail, '等待中', user);
    await waitFor(() => expect(rail).toHaveTextContent('全部暫停中'));
    await user.click(screen.getAllByRole('button', { name: '全部繼續' }).at(-1) as HTMLElement);
    await waitFor(() => expect(rail).not.toHaveTextContent('全部暫停中'));
  });
});

describe('data that could not be read', () => {
  it('says that nothing was lost or runs, and who to tell, in the page’s place', async () => {
    const { user } = open('/team', (crew) => {
      crew.isUnreadable = true;
    });
    const problem = await screen.findByRole('alert');
    expect(problem).toHaveTextContent('這次沒能讀出協作的資料');
    expect(problem).toHaveTextContent('沒有改動，也沒有刪除');
    expect(problem).toHaveTextContent('下次啟動時會自動再試一次');
    expect(screen.queryByRole('button', { name: '新專案' })).toBeNull();
    await user.click(within(problem).getByRole('button', { name: '複製診斷資訊' }));
    expect(await screen.findByText('已複製診斷資訊')).toBeInTheDocument();
    await user.click(within(problem).getByRole('button', { name: '回報問題…' }));
    expect(await screen.findByRole('dialog', { name: '回饋問題或建議' })).toBeInTheDocument();
  });

  it('gives way to the page once it was', async () => {
    const {
      crew,
      rerender: _,
      ...page
    } = open('/team', (each) => {
      each.isUnreadable = true;
    });
    await screen.findByText('這次沒能讀出協作的資料');
    crew.isUnreadable = false;
    act(() => {
      void page.queryClient.invalidateQueries();
    });
    expect(await findRail()).toBeInTheDocument();
    expect(screen.queryByText('這次沒能讀出協作的資料')).toBeNull();
  });
});

describe('an empty page', () => {
  it('offers the first project', async () => {
    open('/team', (crew) => crew.clear());
    expect(await screen.findByRole('button', { name: '新專案' })).toBeInTheDocument();
  });

  it('starts a project with only a lead on its first goal', async () => {
    const { user } = open('/team?project=gsite1');
    const view = await screen.findByRole('region', { name: '新目標' });
    expect(view).toHaveTextContent('現在只有駕駛員');
    await user.click(within(view).getByRole('button', { name: '加入成員' }));
    expect(screen.getByRole('tab', { name: '陣容' })).toHaveAttribute('aria-selected', 'true');
  });
});
