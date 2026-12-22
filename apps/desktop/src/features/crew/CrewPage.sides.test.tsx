// Hiding 對話's two sides and having them back (docs/crew.md, 介面).
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { getUiPreferences, setUiPreferences } from '@/app/uiPreferences';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MockCrew } from '@/ipc/mock/crew';
import { threadIds } from '@/ipc/mock/crew/boardSamples';
import { crewIds, goalIds } from '@/ipc/mock/crew/samples';
import type { CrewTask } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { resetSeen } from './attention/seenStore';
import { setPanelTab } from './board/panelTab';
import { CrewPage } from './CrewPage';
import { resetGoalNews } from './chat/goalNews';
import { requestList } from './chat/showList';
import type { CrewSearch } from './crewSearch';
import { crewMock, findLead, findRail, findTask } from './crewTestKit';

// Each opens the whole page, some of them twice.
vi.setConfig({ testTimeout: 15_000 });

let dispose: (() => void) | null = null;
const width = window.innerWidth;

function setWidth(value: number) {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value });
  act(() => {
    window.dispatchEvent(new Event('resize'));
  });
}

/** Has 對話 measure `value`, as beside a sidebar; nothing has a width here otherwise. */
function setChatWidth(value: number) {
  const measure = HTMLElement.prototype.getBoundingClientRect;
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (
    this: HTMLElement,
  ) {
    const box = measure.call(this);
    return this.matches('[data-mode]') ? { ...box, width: value } : box;
  });
}

/**
 * Has 「等你決定」 told its size as a browser does: once it is laid out, neither hidden nor before
 * `isDrawn`. Nothing has a size here otherwise, and nothing else is told one. Gives back what
 * still waits for it.
 */
function layTrayOut(isDrawn: () => boolean = () => true): ReadonlySet<unknown> {
  const waiting = new Set<unknown>();
  const isLaidOut = (element: Element) => isDrawn() && element.closest('[hidden]') === null;
  vi.spyOn(HTMLElement.prototype, 'getClientRects').mockImplementation(function (
    this: HTMLElement,
  ) {
    const rects = isLaidOut(this) ? [this.getBoundingClientRect()] : [];
    return rects as unknown as DOMRectList;
  });
  class Sizes {
    private readonly tell: () => void;
    private frame = 0;
    constructor(callback: ResizeObserverCallback) {
      this.tell = () => callback([], this as unknown as ResizeObserver);
    }
    observe(element: Element) {
      if (!element.matches('section') || !element.querySelector('[data-card-entry]')) return;
      const look = () => {
        if (isLaidOut(element)) this.tell();
        else this.frame = requestAnimationFrame(look);
      };
      this.frame = requestAnimationFrame(look);
      waiting.add(this);
    }
    unobserve() {}
    disconnect() {
      cancelAnimationFrame(this.frame);
      waiting.delete(this);
    }
  }
  vi.stubGlobal('ResizeObserver', Sizes);
  return waiting;
}

beforeEach(() => {
  localStorage.removeItem('cm:crew-place');
  setUiPreferences({
    crewGoalsCollapsed: false,
    crewGoalsWidth: null,
    crewPanelCollapsed: false,
    crewRailWidth: null,
  });
  setPanelTab(crewIds.app, 'tasks');
  resetGoalNews();
  resetSeen(Date.now() - 60 * 60_000);
});
afterEach(() => {
  dispose?.();
  dispose = null;
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  setWidth(width);
});

function open(path = '/team', prepare?: (crew: MockCrew) => void) {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  prepare?.(crew);
  const rendered = renderWithProviders(<CrewPage />, { path, route: '/team', connection });
  const go = (search: Partial<CrewSearch>) =>
    act(() => rendered.router.navigate({ to: '/team', search }));
  return { ...rendered, connection, crew, go };
}

const button = (name: string | RegExp) => screen.findByRole('button', { name });
const goalsColumn = () => screen.queryByRole('navigation', { name: '目標' });
const taskList = () => screen.queryByRole('complementary', { name: '任務' });
const isHidden = () => {
  const { crewGoalsCollapsed, crewPanelCollapsed } = getUiPreferences();
  return { goals: crewGoalsCollapsed, panel: crewPanelCollapsed };
};
const pass = (ms: number) => act(() => new Promise<void>((done) => setTimeout(done, ms)));
/** 「桌面版捲動卡頓」 asks for nothing, so no other goal of the sample does. */
const quiet = (crew: MockCrew) =>
  crew.changeGoal(goalIds.scroll, { landing: { state: 'open', into: 'main', ahead: 3 } });

describe('hiding a side', () => {
  it('hides the goals from the start of the head, keeps the keyboard there and brings them back', async () => {
    const { user } = open('/team', quiet);
    await findRail();
    const toggle = await button('隱藏目標列表');
    expect(toggle).toHaveAttribute('aria-expanded', 'true');
    const side = document.getElementById(toggle.getAttribute('aria-controls') ?? '');
    expect(side).toContainElement(goalsColumn());
    await user.click(toggle);
    expect(side).not.toBeVisible();
    expect(taskList()).toBeVisible();
    expect(toggle).toHaveAccessibleName('顯示目標列表');
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    expect(toggle).toHaveFocus();
    expect(isHidden()).toEqual({ goals: true, panel: false });
    await user.keyboard('{Enter}');
    expect(goalsColumn()).toBeVisible();
    expect(toggle).toHaveFocus();
    expect(isHidden()).toEqual({ goals: false, panel: false });
  });

  it('hides the tasks from the end of the head, and says there how much waits for the person', async () => {
    const { user } = open();
    await findRail();
    const toggle = await button('隱藏任務列表');
    expect(toggle).toHaveTextContent('');
    await user.click(toggle);
    expect(taskList()).toBeNull();
    expect(goalsColumn()).toBeVisible();
    expect(toggle).toHaveAccessibleName('顯示任務列表，2 個等你');
    expect(toggle).toHaveTextContent('2');
    expect(toggle).toHaveFocus();
    expect(isHidden()).toEqual({ goals: false, panel: true });
    await user.click(toggle);
    expect(taskList()).toBeVisible();
    expect(toggle).toHaveAccessibleName('隱藏任務列表');
    expect(toggle).toHaveTextContent('');
  });

  it('is remembered on another project, in the other mode and as the page opens again', async () => {
    const { user, go, unmount } = open();
    await findRail();
    await user.click(await button('隱藏目標列表'));
    await user.click(await button('隱藏任務列表'));
    await go({ project: crewIds.site });
    await waitFor(() => expect(screen.queryByRole('region', { name: /^駕駛員對話/ })).toBeNull());
    await button(/^顯示目標列表/);
    expect([goalsColumn(), taskList()]).toEqual([null, null]);
    await go({ project: crewIds.app, tab: 'lineup' });
    await go({ project: crewIds.app, tab: 'chat' });
    await findLead();
    expect([goalsColumn(), taskList()]).toEqual([null, null]);
    unmount();
    open();
    await findLead();
    expect([goalsColumn(), taskList()]).toEqual([null, null]);
  });

  it.each([
    ['a goal’s conversation', '/team', /^駕駛員對話/],
    ['a goal to start', '/team?goal=new', '新目標'],
    ['a task in the middle', '/team?task=t00002&at=middle', '任務：登入頁表單樣式'],
  ])('is offered over %s', async (_, path, name) => {
    const { user } = open(path);
    const middle = await screen.findByRole('region', { name });
    await user.click(await button('隱藏目標列表'));
    await user.click(await button('隱藏任務列表'));
    expect([goalsColumn(), taskList()]).toEqual([null, null]);
    expect(middle).toBeVisible();
    expect(await button(/^顯示目標列表/)).toBeVisible();
    expect(await button(/^顯示任務列表/)).toBeVisible();
  });

  it('is offered while the goals are read, and where they cannot be', async () => {
    const { connection } = crewMock();
    dispose = connection.dispose;
    const call = connection.client.call.bind(connection.client);
    let isBroken = false;
    vi.spyOn(connection.client, 'call').mockImplementation((method, ...params) => {
      if (method !== 'crew.goals') return call(method, ...params);
      return isBroken
        ? Promise.reject(new DaemonError(apiError('internal', 'broken')))
        : new Promise<never>(() => {});
    });
    const first = renderWithProviders(<CrewPage />, { path: '/team', route: '/team', connection });
    expect(await screen.findByRole('status', { name: '正在讀取對話' })).toBeVisible();
    await first.user.click(await button('隱藏目標列表'));
    expect(await button('隱藏任務列表')).toBeVisible();
    first.unmount();

    isBroken = true;
    renderWithProviders(<CrewPage />, { path: '/team', route: '/team', connection });
    await screen.findByRole('region', { name: '讀不到這個專案的目標' }, { timeout: 5000 });
    expect(await button('顯示目標列表')).toBeVisible();
    expect(await button('隱藏任務列表')).toBeVisible();
  });
});

describe('the goals’ button while they are hidden', () => {
  beforeEach(() => setUiPreferences({ crewGoalsCollapsed: true }));

  it('has an amber dot while another goal waits for the person', async () => {
    const { user } = open();
    const toggle = await button('顯示目標列表，有別的目標在等你');
    expect(toggle.querySelector('[data-activity="waiting"]')).not.toBeNull();
    await user.click(toggle);
    expect(toggle).toHaveAccessibleName('隱藏目標列表');
    expect(toggle.querySelector('[data-activity]')).toBeNull();
  });

  it('has none for the goal in the middle, whose asks are in sight', async () => {
    const { crew } = open('/team', quiet);
    await findLead();
    expect(crew.goal(goalIds.signIn).counts.needsYou).toBeGreaterThan(0);
    const toggle = await button('顯示目標列表');
    expect(toggle.querySelector('[data-activity]')).toBeNull();
  });

  it('has the accent dot once another goal finished, until that one is opened', async () => {
    const { user, crew } = open('/team', quiet);
    await findLead();
    const toggle = await button('顯示目標列表');
    act(() => {
      const at = new Date().toISOString();
      crew.changeGoal(goalIds.release, {
        landing: { state: 'landed', into: 'main', ahead: 0, at },
      });
    });
    await waitFor(() =>
      expect(toggle).toHaveAccessibleName('顯示目標列表，有別的目標已完成，還沒看'),
    );
    expect(toggle.querySelector('[data-activity="unseen"]')).not.toBeNull();
    await user.click(toggle);
    const goal = within(goalsColumn() as HTMLElement).getByRole('button', {
      name: /^0\.1\.47 發布前檢查/,
    });
    expect(goal).toHaveAccessibleName(/還沒看/);
    await user.click(goal);
    await findLead('0.1.47 發布前檢查');
    expect(goal).not.toHaveAccessibleName(/還沒看/);
  });
});

describe('the tasks’ button while they are hidden', () => {
  beforeEach(() => setUiPreferences({ crewPanelCollapsed: true }));

  /** The member at work on `task` has a question for the person. */
  const ask = (crew: MockCrew, task: string, id: string) =>
    act(() => {
      const at = new Date().toISOString();
      const question = { id, text: '要先做哪一個？', to: 'you', at } as const;
      crew.changeTask(task, { state: 'asking', next: 'you', question });
    });
  const ring = (toggle: HTMLElement) => toggle.querySelector('.ring');

  it('is marked as a member asks, once for each question, until the list is out', async () => {
    const { user, crew } = open();
    const lead = await findLead();
    const box = await within(lead).findByRole('textbox', { name: /^跟駕駛員說話/ });
    await user.click(box);
    const toggle = await button('顯示任務列表，2 個等你');
    expect(toggle).not.toHaveAttribute('data-news');
    ask(crew, 't00004', 'q7');
    await waitFor(() => expect(toggle).toHaveAccessibleName('顯示任務列表，3 個等你，有還沒看的'));
    expect(toggle).toHaveAttribute('data-news');
    const first = ring(toggle);
    expect(first).not.toBeNull();
    // It opens nothing and leaves the keyboard where it is.
    expect(taskList()).toBeNull();
    expect(box).toHaveFocus();

    // The same question told again, then another.
    ask(crew, 't00004', 'q7');
    await pass(50);
    expect(ring(toggle)).toBe(first);
    ask(crew, 't00003', 'q8');
    await waitFor(() => expect(toggle).toHaveAccessibleName('顯示任務列表，4 個等你，有還沒看的'));
    expect(ring(toggle)).not.toBe(first);

    await user.click(toggle);
    expect(toggle).not.toHaveAttribute('data-news');
    await user.click(toggle);
    expect(toggle).toHaveAccessibleName('顯示任務列表，4 個等你');
    expect(toggle).not.toHaveAttribute('data-news');
    expect(ring(toggle)).toBeNull();
  });

  it('is not marked for what came while the list was out', async () => {
    setUiPreferences({ crewPanelCollapsed: false });
    const { user, crew } = open();
    const rail = await findRail();
    const waiting = () => rail.querySelectorAll('[data-card-entry]').length;
    await waitFor(() => expect(waiting()).toBe(2));
    const toggle = await button('隱藏任務列表');
    ask(crew, 't00004', 'q7');
    await waitFor(() => expect(waiting()).toBe(3));
    expect(toggle).toHaveAccessibleName('隱藏任務列表');
    expect(toggle).not.toHaveAttribute('data-news');
    await user.click(toggle);
    expect(toggle).toHaveAccessibleName('顯示任務列表，3 個等你');
    expect(toggle).not.toHaveAttribute('data-news');
  });

  it('stays marked over other pages, quietly, until the task is opened in the middle', async () => {
    const { crew, go } = open();
    await findLead();
    await button('顯示任務列表，2 個等你');
    ask(crew, 't00004', 'q7');
    expect(ring(await button('顯示任務列表，3 個等你，有還沒看的'))).not.toBeNull();
    await go({ tab: 'lineup' });
    await go({ tab: 'chat' });
    const toggle = await button('顯示任務列表，3 個等你，有還沒看的');
    expect(toggle).toHaveAttribute('data-news');
    expect(ring(toggle)).toBeNull();
    await go({ task: 't00004', at: 'middle' });
    await waitFor(() => expect(toggle).toHaveAccessibleName('顯示任務列表，3 個等你'));
    await go({ task: undefined });
    expect(toggle).toHaveAccessibleName('顯示任務列表，3 個等你');
  });

  it('is marked the same way in a narrow window', async () => {
    setWidth(640);
    const { user, crew } = open();
    await findLead();
    const toggle = await button('任務，2 個等你');
    ask(crew, 't00004', 'q7');
    await waitFor(() => expect(toggle).toHaveAccessibleName('任務，3 個等你，有還沒看的'));
    expect(toggle).toHaveAttribute('data-news');
    expect(ring(toggle)).not.toBeNull();
    await user.click(toggle);
    expect(toggle).not.toHaveAttribute('data-news');
    await user.keyboard('{Escape}');
    expect(toggle).toHaveAccessibleName('任務，3 個等你');
    expect(toggle).not.toHaveAttribute('data-news');
  });
});

describe('what is opened while the right side is hidden', () => {
  beforeEach(() => setUiPreferences({ crewPanelCollapsed: true }));

  it('comes out for a task, and goes with it', async () => {
    const { go } = open();
    await findLead();
    expect(taskList()).toBeNull();
    await go({ task: 't00001' });
    const view = await findTask('忘記密碼流程');
    expect(view).toBeVisible();
    expect(await button('隱藏任務列表')).toHaveAttribute('aria-expanded', 'true');
    // Nothing is behind it to go back to, and 「關閉」 is what ends a task.
    expect(within(view).queryByRole('button', { name: '任務' })).toBeNull();
    fireEvent.click(within(view).getByRole('button', { name: '隱藏' }));
    await waitFor(() => expect(view).not.toBeInTheDocument());
    expect(taskList()).toBeNull();
    expect(isHidden().panel).toBe(true);
    expect(await button('顯示任務列表，2 個等你')).toHaveFocus();
  });

  it('gives the keyboard back to what opened the task', async () => {
    const { user } = open();
    const lead = await findLead();
    const [link] = await within(lead).findAllByRole('button', { name: '打開「登入頁表單樣式」' });
    await user.click(link as HTMLElement);
    const view = await findTask('登入頁表單樣式');
    await user.click(within(view).getByRole('button', { name: '隱藏' }));
    await waitFor(() => expect(view).not.toBeInTheDocument());
    expect(link).toHaveFocus();
  });

  it('gives it back to the last of them where several were opened in turn', async () => {
    const { user } = open();
    const lead = await findLead();
    const link = async (title: string) => {
      const [first] = await within(lead).findAllByRole('button', { name: `打開「${title}」` });
      return first as HTMLElement;
    };
    await user.click(await link('登入頁表單樣式'));
    await findTask('登入頁表單樣式');
    const last = await link('登入狀態與權杖更新');
    await user.click(last);
    const view = await findTask('登入狀態與權杖更新');
    await user.click(within(view).getByRole('button', { name: '隱藏' }));
    await waitFor(() => expect(view).not.toBeInTheDocument());
    expect(last).toHaveFocus();
  });

  it('gives it back there too after another task was opened from within', async () => {
    const { user, go } = open();
    const lead = await findLead();
    const [link] = await within(lead).findAllByRole('button', { name: '打開「登入頁表單樣式」' });
    await user.click(link as HTMLElement);
    const first = await findTask('登入頁表單樣式');
    act(() => within(first).getByRole('button', { name: '隱藏' }).focus());
    await go({ task: 't00003' });
    const next = await findTask('登入狀態與權杖更新');
    await waitFor(() => expect(first).not.toBeInTheDocument());
    await user.click(within(next).getByRole('button', { name: '隱藏' }));
    await waitFor(() => expect(next).not.toBeInTheDocument());
    expect(link).toHaveFocus();
  });

  it('leaves the keyboard on its button once the task goes to the middle', async () => {
    const { user } = open();
    const lead = await findLead();
    const [link] = await within(lead).findAllByRole('button', { name: '打開「登入頁表單樣式」' });
    await user.click(link as HTMLElement);
    const view = await findTask('登入頁表單樣式');
    await user.click(within(view).getByRole('button', { name: '在中間打開' }));
    await waitFor(() => expect(view).not.toBeInTheDocument());
    expect(await findTask('登入頁表單樣式')).toBeVisible();
    expect(await button('顯示任務列表，2 個等你')).toHaveFocus();
  });

  it('stays as it is while the next task has to be read first', async () => {
    const { connection, crew, go } = open('/team?task=t00001');
    const before = await findTask('忘記密碼流程');
    const closed = crew.tasks.find((one) => one.state === 'closed') as CrewTask;
    const call = connection.client.call.bind(connection.client);
    let answer = () => {};
    const isAnswered = new Promise<void>((resolve) => {
      answer = resolve;
    });
    vi.spyOn(connection.client, 'call').mockImplementation(async (method, ...params) => {
      const isTheNext = JSON.stringify(params).includes(`"${closed.id}"`);
      if (method === 'crew.taskDetail' && isTheNext) await isAnswered;
      return call(method, ...params);
    });
    await go({ task: closed.id });
    expect(before).toBeVisible();
    expect(await button('隱藏任務列表')).toBeVisible();
    answer();
    expect(await findTask(closed.title)).toBeVisible();
    await waitFor(() => expect(before).not.toBeInTheDocument());
    expect(taskList()).toBeNull();
    expect(isHidden().panel).toBe(true);
  });

  it('stays out from one task to the next, and Escape in it puts it away', async () => {
    const { user, go } = open('/team?task=t00001');
    await findTask('忘記密碼流程');
    await go({ task: 't00003' });
    const view = await findTask('登入狀態與權杖更新');
    act(() => within(view).getByRole('button', { name: '隱藏' }).focus());
    await user.keyboard('{Escape}');
    await waitFor(() => expect(view).not.toBeInTheDocument());
    expect(taskList()).toBeNull();
    expect(isHidden().panel).toBe(true);
  });

  it('comes out for a thread of the board, and goes with it', async () => {
    const { user } = open(`/team?thread=${threadIds.answered}`, (crew) => crew.showBoard());
    const view = await screen.findByRole('region', { name: /^討論：/ });
    expect(view).toBeVisible();
    await user.click(within(view).getByRole('button', { name: '隱藏' }));
    await waitFor(() => expect(view).not.toBeInTheDocument());
    expect(screen.queryByRole('tab', { name: /^討論/ })).toBeNull();
    expect(isHidden().panel).toBe(true);
  });

  it('is put away by its own button, task and all', async () => {
    const { user, router } = open('/team?task=t00001');
    const view = await findTask('忘記密碼流程');
    await user.click(await button('隱藏任務列表'));
    expect(view).not.toBeVisible();
    await waitFor(() => expect(router.state.location.search).not.toHaveProperty('task'));
    expect(await button('顯示任務列表，2 個等你')).toHaveFocus();
    expect(isHidden().panel).toBe(true);
    // Shown again it is the list, not the task put away.
    await user.click(await button('顯示任務列表，2 個等你'));
    expect(await findRail()).toBeVisible();
  });

  it('stays for good once its list is asked for', async () => {
    const { user } = open('/team?task=t00002');
    await findTask('登入頁表單樣式');
    await user.click(await button(/^還有 2 件等你決定/));
    expect(await findRail()).toBeVisible();
    expect(isHidden().panel).toBe(false);
    expect(await button('隱藏任務列表')).toBeVisible();
  });
});

describe('the list asked for from elsewhere', () => {
  beforeEach(() => setUiPreferences({ crewPanelCollapsed: true }));

  const entryWithKeyboard = () => document.activeElement?.closest('[data-card-entry]') ?? null;

  it('is shown for good by what the flow card has no room for', async () => {
    const waiting = layTrayOut();
    const { user } = open('/team', (crew) => crew.showOps());
    await findLead();
    expect(taskList()).toBeNull();
    await user.click(await button(/^還有 \d+ 件$/));
    expect(await findRail()).toBeVisible();
    await waitFor(() => expect(entryWithKeyboard()).not.toBeNull());
    await waitFor(() => expect(waiting.size).toBe(0));
    expect(isHidden().panel).toBe(false);
  });

  it('takes the keyboard as it is drawn, however late that is', async () => {
    let isDrawn = false;
    const waiting = layTrayOut(() => isDrawn);
    const { user } = open('/team', (crew) => crew.showOps());
    await findLead();
    await user.click(await button(/^還有 \d+ 件$/));
    await findRail();
    await pass(700);
    expect(entryWithKeyboard()).toBeNull();
    isDrawn = true;
    await waitFor(() => expect(entryWithKeyboard()).not.toBeNull());
    await waitFor(() => expect(waiting.size).toBe(0));
  });

  it.each(['a press elsewhere', 'a key', 'another page'])(
    'leaves the keyboard alone after %s meanwhile',
    async (what) => {
      let isDrawn = false;
      const waiting = layTrayOut(() => isDrawn);
      const { user, go } = open('/team', (crew) => crew.showOps());
      const lead = await findLead();
      await user.click(await button(/^還有 \d+ 件$/));
      await waitFor(() => expect(waiting.size).toBe(1));
      if (what === 'a key') {
        await user.tab();
      } else if (what === 'another page') {
        await go({ tab: 'lineup' });
        await go({ tab: 'chat' });
        await findRail();
      } else {
        await user.click(within(lead).getByRole('textbox', { name: /^跟駕駛員說話/ }));
      }
      const before = document.activeElement;
      isDrawn = true;
      await pass(50);
      expect(document.activeElement).toBe(before);
      expect(entryWithKeyboard()).toBeNull();
      expect(waiting.size).toBe(0);
    },
  );

  it('is shown for good, on the board, by a notice about it', async () => {
    localStorage.removeItem('cm:crew-braked');
    setPanelTab(crewIds.app, 'board');
    const { user } = open(`/team?goal=${goalIds.scroll}`, (crew) => crew.showBoard());
    const notices = await screen.findByRole('region', { name: /通知|Notifications/ });
    await user.click(await within(notices).findByRole('button', { name: '看討論' }));
    expect(await screen.findByRole('tab', { name: /^討論/ })).toBeVisible();
    expect(isHidden().panel).toBe(false);
  });

  it('is that of its own project, now or once that one shows', async () => {
    const { go } = open();
    await findLead();
    act(() => requestList(crewIds.site));
    expect(taskList()).toBeNull();
    await go({ project: crewIds.site });
    await waitFor(() => expect(taskList()).toBeVisible());
    expect(isHidden().panel).toBe(false);
  });

  it('opens over the conversation only where it was asked for in a narrow window', async () => {
    const { container } = open();
    await findLead();
    const drawer = () => container.querySelector('[data-side="panel"]');
    act(() => requestList(crewIds.app));
    expect(await findRail()).toBeVisible();
    setWidth(640);
    expect(drawer()).toBeNull();
    act(() => requestList(crewIds.app));
    expect(drawer()).not.toBeNull();
  });
});

describe('the edge of a side', () => {
  it.each([
    ['調整目標欄寬度', 'goals', 'ArrowLeft', { crewGoalsWidth: 220 }],
    ['調整右欄寬度', 'panel', 'ArrowRight', { crewRailWidth: 300 }],
  ] as const)(
    '%s: hides it with Return, or stepped past its narrow end',
    async (name, side, narrower, narrowest) => {
      const { user } = open('/team', quiet);
      await findRail();
      const shown = side === 'goals' ? '隱藏目標列表' : '隱藏任務列表';
      const toggle = await button(shown);
      const edge = await screen.findByRole('separator', { name });
      expect(edge).toHaveAccessibleDescription(/Return 隱藏這一欄/);
      act(() => edge.focus());
      await user.keyboard('{Enter}');
      expect(isHidden()[side]).toBe(true);
      expect(screen.queryByRole('separator', { name })).toBeNull();
      expect(toggle).toHaveFocus();

      await user.keyboard('{Enter}');
      expect(toggle).toHaveAccessibleName(shown);
      act(() => edge.focus());
      await user.keyboard('{Home}');
      expect(getUiPreferences()).toMatchObject(narrowest);
      expect(isHidden()[side]).toBe(false);
      await user.keyboard(`{${narrower}}`);
      expect(isHidden()[side]).toBe(true);
      expect(toggle).toHaveFocus();
      // Its width is kept for when it is back.
      expect(getUiPreferences()).toMatchObject(narrowest);
    },
  );

  it.each([
    ['調整目標欄寬度', 'goals', 1],
    ['調整右欄寬度', 'panel', -1],
  ] as const)(
    '%s: folds the side dragged far past its narrow end, which is hidden if let go there',
    async (name, column, outward) => {
      open('/team', quiet);
      await findRail();
      const edge = await screen.findByRole('separator', { name });
      const side = document.getElementById(edge.getAttribute('aria-controls') ?? '');
      const by = (narrower: number) => ({
        pointerId: 1,
        button: 0,
        clientX: 600 - outward * narrower,
      });
      fireEvent.pointerDown(edge, by(0));
      fireEvent.pointerMove(edge, by(80));
      // Under the narrowest it stops, until far under it.
      expect(side).not.toHaveAttribute('data-folded');
      fireEvent.pointerMove(edge, by(240));
      expect(side).toHaveAttribute('data-folded');
      fireEvent.pointerMove(edge, by(-40));
      expect(side).not.toHaveAttribute('data-folded');
      expect(isHidden()[column]).toBe(false);
      fireEvent.pointerMove(edge, by(250));
      fireEvent.pointerUp(edge, by(250));
      expect(isHidden()[column]).toBe(true);
      expect(side).not.toHaveAttribute('data-folded');
      expect(getUiPreferences()).toMatchObject({ crewGoalsWidth: null, crewRailWidth: null });
    },
  );
});

describe('a window with no room for the sides', () => {
  const drawers = () =>
    ['目標', '任務，2 個等你'].map((name) => screen.queryByRole('button', { name }) !== null);
  const columns = () =>
    [/目標列表/, /任務列表/].map((name) => screen.queryByRole('button', { name }) !== null);

  it('opens them over the conversation as before, whatever was hidden, by one button each', async () => {
    setUiPreferences({ crewGoalsCollapsed: true, crewPanelCollapsed: true });
    setWidth(640);
    const { user, container } = open();
    await findLead();
    await button('任務，2 個等你');
    expect([drawers(), columns()]).toEqual([
      [true, true],
      [false, false],
    ]);

    const tasks = await button('任務，2 個等你');
    await user.click(tasks);
    expect(container.querySelector('[data-side="panel"]')).not.toBeNull();
    expect(await findRail()).toBeVisible();
    await user.keyboard('{Escape}');
    expect(container.querySelector('[data-side]')).toBeNull();
    expect(tasks).toHaveFocus();
    const goals = await button('目標');
    await user.click(goals);
    expect(container.querySelector('[data-side="goals"]')).not.toBeNull();
    await user.keyboard('{Escape}');
    expect(goals).toHaveFocus();
    expect(isHidden()).toEqual({ goals: true, panel: true });

    // Wide again they are as the person left them.
    setWidth(1440);
    expect([drawers(), columns()]).toEqual([
      [false, false],
      [true, true],
    ]);
    expect([goalsColumn(), taskList()]).toEqual([null, null]);
  });

  it('has a button of its kind for each side where only one fits', async () => {
    setWidth(960);
    const { user } = open('/team', quiet);
    await findLead();
    await button('任務，2 個等你');
    expect([drawers(), columns()]).toEqual([
      [false, true],
      [true, false],
    ]);
    await user.click(await button('隱藏目標列表'));
    expect(goalsColumn()).toBeNull();
    expect([drawers(), columns()]).toEqual([
      [false, true],
      [true, false],
    ]);
  });

  it('gives the goals the room of the tasks once those are hidden', async () => {
    // The window as it first opens, beside its sidebar.
    setWidth(1180);
    setChatWidth(956);
    const { user } = open('/team', quiet);
    await findRail();
    const tasksOnly = [
      [true, false],
      [false, true],
    ];
    await waitFor(() => expect([drawers(), columns()]).toEqual(tasksOnly));
    await user.click(await button('隱藏任務列表'));
    expect([drawers(), columns()]).toEqual([
      [false, false],
      [true, true],
    ]);
    expect(goalsColumn()).toBeVisible();
    await user.click(await button('顯示任務列表，2 個等你'));
    expect([drawers(), columns()]).toEqual(tasksOnly);
  });

  it('goes back from a task to the list there, hidden or not', async () => {
    setUiPreferences({ crewPanelCollapsed: true });
    setWidth(640);
    const { user, container } = open('/team?task=t00001');
    const view = await findTask('忘記密碼流程');
    await user.click(within(view).getByRole('button', { name: '任務' }));
    expect(await findRail()).toBeVisible();
    expect(container.querySelector('[data-side="panel"]')).not.toBeNull();
    expect(isHidden().panel).toBe(true);
  });
});
