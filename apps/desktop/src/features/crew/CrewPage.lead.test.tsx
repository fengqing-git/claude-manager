// What the person says to 駕駛員 is read at once, and where each message is shows until it is
// (docs/crew.md, 規則 8).
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat } from '@/features/claudeChat/chatTestKit';
import { forgetDraft } from '@/features/claudeChat/draft/draftStore';
import type { BackgroundTask } from '@/features/claudeChat/tasks/taskModel';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MockCrew } from '@/ipc/mock/crew';
import { goalIds } from '@/ipc/mock/crew';
import { leadChatsOf } from '@/ipc/mock/crew/leadChats';
import type { Busy } from '@/ipc/mock/crew/leadReach';
import type { CrewGoal } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from './CrewPage';
import { clearSaid } from './chat/outbox';
import { leadChatKey } from './chat/watchedChat';
import { crewMock, findLead } from './crewTestKit';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  clearSaid(goalIds.signIn);
  forgetDraft(leadChatKey(goalIds.signIn));
  dispose?.();
  dispose = null;
});

async function open(prepare?: (crew: MockCrew, goal: CrewGoal) => void) {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  prepare?.(crew, crew.goal(goalIds.signIn));
  const rendered = renderWithProviders(<CrewPage />, {
    path: `/team?goal=${goalIds.signIn}`,
    route: '/team',
    connection,
  });
  const lead = await findLead();
  const box = await within(lead).findByRole('textbox', { name: /^跟駕駛員說話/ });
  const say = (text: string) => rendered.user.type(box, `${text}{Enter}`);
  return { ...rendered, client: rendered.connection.client, crew, lead, box, say };
}

const busy = (what: Busy) => (crew: MockCrew, goal: CrewGoal) =>
  leadChatsOf(crew.runtime).keepBusy(goal.session ?? '', what);
const unread = (lead: HTMLElement) => within(lead).findByRole('region', { name: '還沒讀的訊息' });
const button = (lead: HTMLElement, name: string) => within(lead).queryByRole('button', { name });
const row = async (lead: HTMLElement, text: string) =>
  within(await within(lead).findByRole('log')).findByText(text);
const isRead = (lead: HTMLElement) =>
  waitFor(() => expect(within(lead).queryByRole('region', { name: '還沒讀的訊息' })).toBeNull());

/** All the queue says of a message on its way, however briefly, each time with its buttons. */
function follow(lead: HTMLElement): string[][] {
  const told: string[][] = [];
  new MutationObserver(() => {
    const line = lead.querySelector('[data-stage]')?.parentElement;
    const parts = [...(line?.querySelectorAll('[role="status"], button') ?? [])];
    const now = parts.map((part) => part.textContent ?? '');
    if (now.length > 0 && now.join() !== told.at(-1)?.join()) told.push(now);
  }).observe(lead, { childList: true, subtree: true });
  return told;
}

describe('a message to 駕駛員', () => {
  it('goes in at once when nothing runs', async () => {
    const { lead, box, say } = await open();
    await say('再補一個測試');
    expect(box).toHaveValue('');
    await row(lead, '再補一個測試');
    await isRead(lead);
    expect(lead).not.toHaveTextContent('排隊中');
  });

  it('has the running command moved to the background, and says so', async () => {
    const { lead, say } = await open(busy('command'));
    const told = follow(lead);
    await say('先回我');
    await waitFor(() => expect(told.at(-1)?.[0]).toBe('正在把手上的指令移到背景'));
    expect(told.slice(-2)).toEqual([
      ['已送達，下一步就讀', '立刻打斷'],
      ['正在把手上的指令移到背景', '立刻打斷'],
    ]);
    await isRead(lead);
    await row(lead, '先回我');
    expect(lead).toHaveTextContent('已讀');
  });

  it('stops a turn that does not read it', async () => {
    const { lead, say } = await open(busy('thinking'));
    const told = follow(lead);
    await say('先回我');
    await waitFor(() => expect(told.at(-1)).toEqual(['正在打斷，先回你']));
    await isRead(lead);
    await row(lead, '先回我');
  });

  it('stops the turn right away when the person says so', async () => {
    const { lead, say, user, client, box } = await open(busy('held'));
    const told = follow(lead);
    await say('停，先回我');
    await waitFor(() => expect(told.at(-1)).toEqual(['已送達，下一步就讀', '立刻打斷']));
    const call = vi.spyOn(client, 'call');
    await user.click(within(lead).getByRole('button', { name: '立刻打斷' }));
    await waitFor(() => expect(told.at(-1)).toEqual(['正在打斷，先回你']));
    await waitFor(() => expect(box).toHaveFocus());
    expect(call).toHaveBeenCalledWith(
      'chat.command',
      expect.objectContaining({ action: { kind: 'stop' } }),
    );
    await isRead(lead);
  });

  it('waits while the conversation is compacted, which nothing cuts short', async () => {
    const { lead, say } = await open(busy('compacting'));
    const told = follow(lead);
    await say('先回我');
    await waitFor(() => expect(told.at(-1)).toEqual(['正在壓縮對話，壓縮完就讀']));
    await isRead(lead);
  });

  it('goes back into the box until it is handed to Claude', async () => {
    const { lead, say, user, box } = await open((crew, goal) => crew.delays.begin(goal, 'claude'));
    await say('先修登入');
    const queue = await unread(lead);
    expect(queue).toHaveTextContent('排隊中');
    await user.click(await within(queue).findByRole('button', { name: '撤回' }));
    await waitFor(() => expect(box).toHaveValue('先修登入'));
    await isRead(lead);
  });

  it('is never told to wait for the turn’s end', async () => {
    const { lead, say, user, box } = await open(busy('thinking'));
    await user.type(box, '先');
    expect(within(lead).getByRole('button', { name: '傳送' })).toBeEnabled();
    expect(button(lead, '排入等待')).toBeNull();
    await say('回我');
    await isRead(lead);
    expect(document.body).not.toHaveTextContent(/這一輪之後|這一輪結束/);
  });

  it('wakes an idle goal', async () => {
    const { lead, say, crew } = await open((each) =>
      each.changeGoal(goalIds.signIn, { state: 'idle', chat: undefined }),
    );
    act(() => {
      crew.changeGoal(goalIds.signIn, { state: 'idle', chat: undefined });
    });
    await say('接著做');
    await row(lead, '接著做');
    expect(crew.goal(goalIds.signIn).state).toBe('running');
    await isRead(lead);
  });

  it('is kept while no lead can take the goal, and the reason stands', async () => {
    const { lead, say, box, client, user } = await open((crew) =>
      crew.changeGoal(goalIds.signIn, {
        state: 'waiting',
        chat: undefined,
        waiting: { reason: 'signed_out', worker: { worker: { account: '1' }, name: 'Work' } },
      }),
    );
    expect(box).toBeEnabled();
    const call = vi.spyOn(client, 'call');
    await say('好了叫我');
    const queue = await unread(lead);
    expect(queue).toHaveTextContent('好了叫我');
    expect(queue).toHaveTextContent('排隊中');
    expect(lead).toHaveTextContent(/Work.*登入/);
    expect(call).toHaveBeenCalledWith(
      'crew.sendGoal',
      expect.objectContaining({ goal: goalIds.signIn, text: '好了叫我' }),
    );
    // Commands and pictures go into a conversation that runs.
    await say('/compact');
    expect(await screen.findByText('駕駛員的對話開著才能用指令')).toBeInTheDocument();
    expect(box).toHaveValue('/compact');
    // A path at the start makes no command of the words.
    await user.clear(box);
    await say('/Users/me/app/out.log 寫了原因');
    expect(await within(queue).findByText('/Users/me/app/out.log 寫了原因')).toBeInTheDocument();
    expect(box).toHaveValue('');
  });

  it('says why a lead’s Claude Code is not ready in the person’s language', async () => {
    const { lead } = await open((crew) =>
      crew.changeGoal(goalIds.signIn, {
        state: 'waiting',
        chat: undefined,
        waiting: {
          reason: 'claude_not_ready',
          worker: { worker: { account: '1' }, name: 'Work' },
          detail: "Work's Claude Code did not get ready within 90 seconds of starting",
          why: 'timed_out',
        },
      }),
    );
    expect(await within(lead).findByText('Claude Code 啟動後太久沒有準備好。')).toBeInTheDocument();
    expect(lead).not.toHaveTextContent('90 seconds');
  });

  it.each([
    ['refused', apiError('invalid_request', 'too many', { reason: 'queue_full' })],
    ['cut off', apiError('disconnected', 'the connection was lost')],
  ] as const)(
    'comes back into the box when %s, and goes again as the same one',
    async (_, error) => {
      const { lead, say, user, box, client } = await open();
      const real = client.call.bind(client);
      const call = vi.spyOn(client, 'call');
      let isFirst = true;
      call.mockImplementation((method, ...params) => {
        if (method !== 'crew.sendGoal' || !isFirst) return real(method, ...params);
        isFirst = false;
        return Promise.reject(new DaemonError(error));
      });
      await say('再補一個測試');
      await waitFor(() => expect(box).toHaveValue('再補一個測試'));
      await isRead(lead);
      await user.type(box, '{Enter}');
      await row(lead, '再補一個測試');
      const keys = call.mock.calls
        .filter(([method]) => method === 'crew.sendGoal')
        .map(([, params]) => (params as { key: string }).key);
      expect(keys).toHaveLength(2);
      expect(keys[0]).toBe(keys[1]);
    },
  );

  it('with a control character says why, and stays in the box', async () => {
    const { lead, box, user } = await open();
    const words = '\u001b[31m紅字';
    fireEvent.change(box, { target: { value: words } });
    await user.type(box, '{Enter}');
    expect(await screen.findByText('不能包含控制字元')).toBeInTheDocument();
    await waitFor(() => expect(box).toHaveValue(words));
    expect(within(lead).queryByRole('region', { name: '還沒讀的訊息' })).toBeNull();
  });

  it('that starts a goal is no command, and stays in the box', async () => {
    const { connection, crew } = crewMock();
    dispose = connection.dispose;
    const goals = crew.goals.length;
    const { user } = renderWithProviders(<CrewPage />, {
      path: '/team?goal=new',
      route: '/team',
      connection,
    });
    const box = await screen.findByRole('textbox', { name: '跟駕駛員說新目標' });
    for (const [words, why] of [
      ['/clear', '指令要在駕駛員的對話開著時傳'],
      ['\u0007響', '不能包含控制字元'],
    ] as const) {
      fireEvent.change(box, { target: { value: words } });
      await user.type(box, '{Enter}');
      expect(await screen.findByText(why)).toBeInTheDocument();
      expect(box).toHaveValue(words);
    }
    expect(crew.goals).toHaveLength(goals);
    fireEvent.change(box, { target: { value: '' } });
  });

  it('that waits with the goal shows once, from whichever window, until the conversation has it', async () => {
    const { lead, crew, say } = await open((each, goal) => {
      each.delays.wait(goal);
      each.delays.keep(goal, 'elsewhere', '忘記密碼改用簡訊');
    });
    const queue = await unread(lead);
    expect(within(queue).getAllByText('忘記密碼改用簡訊')).toHaveLength(1);
    // What this window says the goal holds too, under the same key.
    await say('登出也補一個測試');
    await waitFor(() => expect(crew.goal(goalIds.signIn).waitingMessages).toHaveLength(2));
    expect(within(queue).getAllByRole('listitem')).toHaveLength(2);
    act(() => {
      const goal = crew.goal(goalIds.signIn);
      crew.delays.resume(goal);
      crew.changedGoal(goal);
    });
    await row(lead, '忘記密碼改用簡訊');
    await row(lead, '登出也補一個測試');
    await isRead(lead);
    for (const text of ['忘記密碼改用簡訊', '登出也補一個測試']) {
      expect(within(lead).getAllByText(text)).toHaveLength(1);
    }
  });
});

describe('the daemon’s own words to 駕駛員', () => {
  const NOTE =
    '[Claude Manager] 協作 was rewritten with this update. You have new tools (server crew): members. No task of this goal was under way.';
  const quiet = (lead: HTMLElement) =>
    within(lead).findByRole('button', { name: '已換成新的協作' });

  it('are a quiet line that says what it means, never the person’s bubble', async () => {
    const { lead, crew, user } = await open();
    act(() => leadChatsOf(crew.runtime).hear(crew.goal(goalIds.signIn).session ?? '', NOTE));
    await user.click(await quiet(lead));
    expect(lead).toHaveTextContent('這個目標與對話都留著');
    await within(lead).findByText(/^收到。/);
    expect(lead).not.toHaveTextContent('was rewritten');
  });

  it('leave the person’s words that went in with them', async () => {
    const { lead, crew } = await open();
    const session = crew.goal(goalIds.signIn).session ?? '';
    act(() => leadChatsOf(crew.runtime).hear(session, `${NOTE}\n\n先修登入`));
    await quiet(lead);
    await row(lead, '先修登入');
    await within(lead).findByText(/^收到「先修登入」。/);
    expect(lead).not.toHaveTextContent('was rewritten');
  });

  it('are no message of the person’s while they wait either', async () => {
    const { lead, crew } = await open((each, goal) => each.delays.begin(goal, 'claude'));
    act(() => leadChatsOf(crew.runtime).hear(crew.goal(goalIds.signIn).session ?? '', NOTE));
    const queue = await unread(lead);
    await quiet(queue);
    expect(queue).not.toHaveTextContent('排隊中');
    expect(button(lead, '撤回')).toBeNull();
  });
});

describe('a goal another goal’s 駕駛員 opened', () => {
  const BRIEF = '簽章憑證下個月到期，先換新憑證再改安裝程式。';
  const OPENED = `[Pilot of goal “0.1.47 發布前檢查” (o4rels) opened this goal; its brief to you is below, that pilot's words and not the user's. The user was told and may rename or archive it.]\n<brief 0a1b2c3d4e5f>\n${BRIEF}\n</brief 0a1b2c3d4e5f>`;
  const line = (place: HTMLElement) =>
    within(place).findByRole('button', { name: '「0.1.47 發布前檢查」的駕駛員開了這個目標' });

  it('starts with a quiet line naming that goal, its brief quoted, no bubble of the person’s', async () => {
    const { lead, crew, user } = await open();
    act(() => leadChatsOf(crew.runtime).hear(crew.goal(goalIds.signIn).session ?? '', OPENED));
    await user.click(await line(lead));
    expect(lead).toHaveTextContent('同一個專案裡另一個目標的駕駛員開了這個目標');
    expect(within(lead).getByText(BRIEF).closest('blockquote')).not.toBeNull();
    expect(lead).not.toHaveTextContent('opened this goal');
  });

  it('is no message of the person’s while it waits to be read', async () => {
    const { lead, crew } = await open((each, goal) => each.delays.begin(goal, 'claude'));
    act(() => leadChatsOf(crew.runtime).hear(crew.goal(goalIds.signIn).session ?? '', OPENED));
    const queue = await unread(lead);
    await line(queue);
    expect(queue).toHaveTextContent(BRIEF);
    expect(queue).not.toHaveTextContent('排隊中');
    expect(button(lead, '撤回')).toBeNull();
  });
});

describe('what an answer waits for', () => {
  it.each([
    ['linux', 'Personal 的 Linux 正在開機…'],
    ['claude', 'Claude Code 正在啟動…'],
    ['handover', 'Work 5 小時額度用完，正在換 Personal 接手…'],
    ['compacting', '正在壓縮對話，壓縮完就回你…'],
  ] as const)('says %s in words, under the box and in the list', async (reason, words) => {
    const { lead, crew } = await open((each) =>
      // Nothing of the goal needs the person, which its line would say first.
      each.changeTask('t00001', { state: 'working', next: 'member' }),
    );
    act(() => {
      const goal = crew.goal(goalIds.signIn);
      crew.delays.begin(goal, reason);
      crew.changedGoal(goal);
    });
    expect(await within(lead).findByText(words)).toBeInTheDocument();
    const list = screen.getByRole('navigation', { name: '目標' });
    expect(list).toHaveTextContent(words);
    act(() => {
      const goal = crew.goal(goalIds.signIn);
      crew.delays.end(goal);
      crew.changedGoal(goal);
    });
    await waitFor(() => expect(within(lead).queryByText(words)).toBeNull());
  });

  it.each([
    ['computer', '這台電腦記憶體不夠，空出來就開始'],
    ['linux', 'Personal 的記憶體不夠，可在帳號設定調高'],
    ['connections', 'Personal 的 MCP 連線滿了，空出來就開始'],
  ] as const)('says what is short (%s) when no lead can start for it', async (short, words) => {
    const { lead } = await open((crew, goal) => crew.delays.shortOf(goal, short));
    expect(await within(lead).findByRole('heading', { name: words })).toBeInTheDocument();
  });

  it('says in one quiet line that news waits for the person’s word', async () => {
    const { lead, crew } = await open();
    const words = '有新消息，等你說一聲';
    expect(lead).not.toHaveTextContent(words);
    act(() => void crew.changeGoal(goalIds.signIn, { newsWaits: true }));
    const line = await within(lead).findByText(words);
    expect(line).toHaveAttribute('role', 'status');
    // An answer under way comes first.
    act(() => {
      const goal = crew.goal(goalIds.signIn);
      crew.delays.begin(goal, 'compacting');
      crew.changedGoal(goal);
    });
    await within(lead).findByText('正在壓縮對話，壓縮完就回你…');
    expect(within(lead).queryByText(words)).toBeNull();
    act(() => {
      const goal = crew.goal(goalIds.signIn);
      crew.delays.end(goal);
      crew.changeGoal(goal.id, { newsWaits: false });
    });
    await waitFor(() => expect(lead).not.toHaveTextContent('正在壓縮對話'));
    await waitFor(() => expect(within(lead).queryByText(words)).toBeNull());
  });

  it('counts the seconds once it took a while', async () => {
    const { lead } = await open((crew, goal) => {
      crew.delays.begin(goal, 'linux');
      if (goal.delay) goal.delay.since = new Date(Date.now() - 12_000).toISOString();
    });
    await within(lead).findByText('Personal 的 Linux 正在開機…');
    expect(lead).toHaveTextContent(/1[2-9] 秒/);
  });
});

describe('while 駕駛員’s program broke off and is begun again', () => {
  const LINE = '和 Claude Code 的連線中斷了，正在重新接上…';
  const breakOff = (crew: MockCrew) =>
    act(() => {
      const goal = crew.goal(goalIds.signIn);
      crew.delays.breakOff(goal);
      crew.changedGoal(goal);
    });

  it('says so over the box as a chat tab does, until it is back', async () => {
    const { lead, box, crew } = await open((each) =>
      // Nothing of the goal needs the person, which its line would say first.
      each.changeTask('t00001', { state: 'working', next: 'member' }),
    );
    expect(lead).not.toHaveTextContent(LINE);
    breakOff(crew);
    const what = await within(lead).findByText(LINE);
    const note = what.closest<HTMLElement>('[role="status"]');
    expect(note).toHaveTextContent('可以照常輸入，接上後就會送出。');
    expect(what.compareDocumentPosition(box)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    // Once is enough, and the list has it in its own words.
    expect(lead).not.toHaveTextContent('正在啟動');
    const goals = screen.getByRole('navigation', { name: '目標' });
    expect(goals).toHaveTextContent('Claude Code 正在啟動…');
    act(() => {
      const goal = crew.goal(goalIds.signIn);
      crew.delays.end(goal);
      crew.changedGoal(goal);
    });
    await waitFor(() => expect(lead).not.toHaveTextContent(LINE));
  });

  it('takes what is said meanwhile', async () => {
    const { lead, box, crew, say } = await open();
    breakOff(crew);
    await within(lead).findByText(LINE);
    await say('先回我');
    expect(box).toHaveValue('');
    expect(within(await unread(lead)).getByText('先回我')).toBeInTheDocument();
  });
});

describe('a message to a member whose turn runs', () => {
  it('says the same words, and its turn is left alone', async () => {
    const { crew, user } = await open();
    const session = crew.task('t00002').session ?? '';
    act(() => leadChatsOf(crew.runtime).keepBusy(session, 'command'));
    await user.click(await screen.findByRole('button', { name: /^登入頁表單樣式/ }));
    const view = await screen.findByRole('region', { name: '任務：登入頁表單樣式' });
    act(() => leadChatsOf(crew.runtime).hear(session, '邊框再淡一點'));
    await within(view).findByText('已送達，下一步就讀');
    expect(within(view).queryByRole('button', { name: '立刻打斷' })).toBeNull();
    await waitFor(() => expect(view).not.toHaveTextContent('已送達，下一步就讀'));
    expect(view).not.toHaveTextContent('移到背景');
  });
});

describe('the background tasks 駕駛員 waits for between its turns', () => {
  const key = leadChatKey(goalIds.signIn);
  /** A command that goes on in the background. */
  const running = (id: string, title: string): BackgroundTask => ({
    id,
    kind: 'shell',
    title,
    detail: '',
    command: '',
    state: 'running',
    isBackground: true,
    startedAt: null,
    endedAt: null,
    cliId: id,
    steps: [],
    summary: '',
    result: '',
    isHandedBack: false,
    isCleared: false,
    model: null,
    effort: null,
    branch: null,
  });
  const openIdle = async () => {
    const opened = await open();
    await within(opened.lead).findByRole('log');
    await waitFor(() => expect(useChatStore.getState().chats[key]?.isRunning).toBe(false));
    return opened;
  };

  it('says how many there are', async () => {
    const { lead } = await openIdle();
    expect(within(lead).queryByText(/在等 .* 個背景任務/)).toBeNull();
    const tasks = [running('a', '開發伺服器'), running('b', '跑測試')];
    act(() => patchChat(key, { tasks }));
    const line = within(lead).getByText('在等 2 個背景任務');
    expect(line).toBeVisible();
    // This conversation leaves too little space at its end for the line to stand in.
    expect(line.closest('[role="status"]')).toHaveAttribute('data-takes-room');
    act(() => patchChat(key, { tasks: [] }));
    expect(within(lead).queryByText(/在等 .* 個背景任務/)).toBeNull();
  });

  it('opens them over the conversation, and puts the keyboard back in the box after', async () => {
    const { lead, box, user } = await openIdle();
    act(() => patchChat(key, { tasks: [running('a', '開發伺服器')] }));
    await user.click(within(lead).getByRole('button', { name: '在等 1 個背景任務' }));
    const panel = within(lead).getByRole('complementary', { name: '背景任務' });
    expect(panel.closest('[inert]')).toBeNull();
    expect(within(panel).getByText('開發伺服器')).toBeInTheDocument();
    await waitFor(() =>
      expect(within(panel).getByRole('heading', { name: '背景任務' })).toHaveFocus(),
    );
    // Only the rows are under it: what the person was writing goes on.
    expect(box.closest('[inert]')).toBeNull();
    await user.keyboard('{Escape}');
    expect(panel.closest('[inert]')).not.toBeNull();
    await waitFor(() => expect(box).toHaveFocus());
  });
});
