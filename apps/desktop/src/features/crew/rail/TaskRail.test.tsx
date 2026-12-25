import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { CrewTask } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from '../CrewPage';
import { crewMock, findRail, findTask, rowOf, unfoldRail } from '../crewTestKit';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  dispose?.();
  dispose = null;
});

function open(path = '/team') {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  const rendered = renderWithProviders(<CrewPage />, { path, route: '/team', connection });
  const taskNow = (task: string) =>
    (crew.handlers()['crew.taskDetail']({ task }) as { task: CrewTask }).task;
  return { ...rendered, crew, taskNow };
}

const head = (rail: HTMLElement, name: string) =>
  within(rail).getByRole('button', { name: new RegExp(`^${name}，`) });

const headings = (rail: HTMLElement) =>
  within(rail)
    .getAllByRole('heading', { level: 3 })
    .map((each) => each.textContent);

const rowsIn = (rail: HTMLElement, group: string) => [
  ...rail.querySelectorAll<HTMLElement>(`[data-group="status:${group}"] [data-task-open]`),
];

/** The rail with its working group open. */
async function atWork(path = '/team') {
  const page = open(path);
  const rail = await findRail();
  await waitFor(() => expect(rail.querySelector('[data-group-head]')).not.toBeNull());
  await unfoldRail(rail, '進行中', page.user);
  return { ...page, rail };
}

describe('the folding groups', () => {
  it('pins what waits for the person above them', async () => {
    const { rail } = await atWork();
    const tray = await within(rail).findByRole('region', { name: '等你決定，2 件' });
    // A member's question is a card whose head opens its task.
    expect(rowOf(tray, 't00001')).not.toBeNull();
  });

  it('draws rows only while open, and stays as the person left it', async () => {
    const first = await atWork();
    await first.user.click(head(first.rail, '進行中'));
    expect(head(first.rail, '進行中')).toHaveAttribute('aria-expanded', 'false');
    expect(rowOf(first.rail, 't00002')).toBeNull();
    first.unmount();
    dispose?.();
    open();
    const rail = await findRail();
    await waitFor(() => expect(rail.querySelector('[data-group-head]')).not.toBeNull());
    expect(head(rail, '進行中')).toHaveAttribute('aria-expanded', 'false');
  });

  it('folds and unfolds by the arrow keys, and goes back to the heading', async () => {
    const { user, rail } = await atWork();
    const working = head(rail, '進行中');
    act(() => working.focus());
    await user.keyboard('{ArrowLeft}');
    expect(working).toHaveAttribute('aria-expanded', 'false');
    await user.keyboard('{ArrowRight}');
    expect(working).toHaveAttribute('aria-expanded', 'true');
    await user.keyboard('{ArrowRight}');
    expect(rowsIn(rail, 'working')[0]).toHaveFocus();
    await user.keyboard('{ArrowLeft}');
    expect(working).toHaveFocus();
  });

  it('groups by member on request, and keeps that', async () => {
    const first = await atWork();
    await first.user.click(within(first.rail).getByRole('radio', { name: '依成員' }));
    expect(headings(first.rail)[0]).toBe('等你決定2');
    expect(head(first.rail, '前端')).toBeInTheDocument();
    expect(within(first.rail).queryByRole('toolbar', { name: '只看某位成員' })).toBeNull();
    first.unmount();
    dispose?.();
    open();
    const rail = await findRail();
    await waitFor(() => expect(within(rail).getByRole('radio', { name: '依成員' })).toBeChecked());
  });

  it('opens the group of the task just looked at', async () => {
    const { user } = open('/team?task=t00007');
    const view = await findTask('登入流程測試');
    await user.click(within(view).getByRole('button', { name: '任務' }));
    const rail = await findRail();
    await waitFor(() => expect(rowOf(rail, 't00007')).toHaveFocus());
    expect(head(rail, '等待中')).toHaveAttribute('aria-expanded', 'true');
    await user.click(head(rail, '等待中'));
    expect(rowOf(rail, 't00007')).toBeNull();
  });
});

describe('a stopped task in the list', () => {
  const actionsOf = async () => {
    const page = open();
    const rail = await findRail();
    await unfoldRail(rail, '停下了', page.user);
    const actions = within(rail).getByRole('group', { name: /的動作$/ });
    return { ...page, rail, actions };
  };

  it('continues from its row', async () => {
    const { user, actions, taskNow } = await actionsOf();
    await user.click(within(actions).getByRole('button', { name: '繼續' }));
    await waitFor(() => expect(taskNow('t00005').state).toBe('working'));
  });

  it('is handed to someone else', async () => {
    const { user, actions, taskNow } = await actionsOf();
    await user.click(within(actions).getByRole('button', { name: '換人' }));
    await user.click(await screen.findByRole('menuitem', { name: /^調研/ }));
    await waitFor(() => expect(taskNow('t00005').memberName).toBe('調研'));
    // Said even though the row's buttons are gone by then.
    expect(await screen.findByText('已交給調研')).toBeInTheDocument();
  });

  it('is closed, discarding only once confirmed', async () => {
    const { user, actions, taskNow } = await actionsOf();
    await user.click(within(actions).getByRole('button', { name: '關閉' }));
    await user.click(await screen.findByRole('menuitem', { name: /^丟掉/ }));
    const confirm = await screen.findByRole('alertdialog');
    expect(taskNow('t00005').state).toBe('stopped');
    await user.click(within(confirm).getByRole('button', { name: '丟掉' }));
    await waitFor(() => expect(taskNow('t00005').closed?.how).toBe('discarded'));
  });
});

describe('several tasks at once', () => {
  const pick = async () => {
    const page = await atWork();
    await page.user.click(within(page.rail).getByRole('button', { name: '選取' }));
    const bar = () => within(page.rail).getByRole('region', { name: '選取任務的動作' });
    return { ...page, bar };
  };

  it('picks by presses, ranges and whole groups, and says what each action takes', async () => {
    const { user, rail, bar } = await pick();
    await unfoldRail(rail, '停下了', user);
    const [first, , third] = rowsIn(rail, 'working') as [HTMLElement, HTMLElement, HTMLElement];
    await user.click(first);
    expect(first).toHaveAttribute('aria-pressed', 'true');
    await user.keyboard('{Shift>}');
    await user.click(third);
    await user.keyboard('{/Shift}');
    expect(bar()).toHaveTextContent('已選 3 個');
    expect(
      within(bar()).getByRole('button', { name: '合併：選的任務沒有可以合併的成果' }),
    ).toHaveAttribute('aria-disabled', 'true');
    await user.click(within(rail).getByRole('checkbox', { name: '選取「停下了」全部' }));
    expect(bar()).toHaveTextContent('已選 4 個');
    // The ways on of a stopped row give way to picking it.
    expect(within(rail).queryByRole('group', { name: /的動作$/ })).toBeNull();
    expect(within(bar()).getByRole('button', { name: '關閉 1 個任務' })).toBeInTheDocument();
  });

  it('picks on with Shift and the arrows, all with ⌘A, and ends with Escape', async () => {
    const { user, rail, bar } = await pick();
    const [first, second] = rowsIn(rail, 'working') as [HTMLElement, HTMLElement];
    act(() => first.focus());
    await user.keyboard('{Shift>}{ArrowDown}{/Shift}');
    expect(second).toHaveFocus();
    expect(bar()).toHaveTextContent('已選 2 個');
    await user.keyboard('{Meta>}a{/Meta}');
    expect(within(bar()).queryByRole('button', { name: '全選' })).toBeNull();
    await user.keyboard('{Escape}');
    expect(within(rail).queryByRole('region', { name: '選取任務的動作' })).toBeNull();
    expect(within(rail).getByRole('button', { name: '選取' })).toBeInTheDocument();
  });

  it('continues the stopped ones among them and lets go of those', async () => {
    const { user, rail, bar, taskNow } = await pick();
    await unfoldRail(rail, '停下了', user);
    await user.click(rowsIn(rail, 'working')[0] as HTMLElement);
    await user.click(rowOf(rail, 't00005') as HTMLElement);
    await user.click(within(bar()).getByRole('button', { name: '讓 1 個任務繼續' }));
    await waitFor(() => expect(taskNow('t00005').state).toBe('working'));
    expect(await screen.findByText('1 個任務已繼續')).toBeInTheDocument();
    await waitFor(() => expect(bar()).toHaveTextContent('已選 1 個'));
  });

  it('says why one did not go, in the page’s own words', async () => {
    const { user, rail, bar, crew } = await pick();
    await unfoldRail(rail, '停下了', user);
    await user.click(rowOf(rail, 't00005') as HTMLElement);
    // It went on elsewhere, which the list has not heard of yet.
    crew.task('t00005').state = 'working';
    await user.click(within(bar()).getByRole('button', { name: '讓 1 個任務繼續' }));
    expect(await screen.findByText(/：現在不能這樣做$/)).toBeInTheDocument();
  });

  it('sends them a few words', async () => {
    const { user, rail, bar } = await pick();
    const [first, second] = rowsIn(rail, 'working') as [HTMLElement, HTMLElement];
    await user.click(first);
    await user.click(second);
    await user.click(within(bar()).getByRole('button', { name: '傳話給 2 個任務' }));
    const field = await screen.findByRole('textbox', { name: '傳話給 2 個任務' });
    await user.type(field, '先停');
    // Escape closes the words, not the picking, and keeps what was typed.
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('textbox', { name: /^傳話給/ })).toBeNull());
    await user.click(within(bar()).getByRole('button', { name: '傳話給 2 個任務' }));
    const again = await screen.findByRole('textbox', { name: '傳話給 2 個任務' });
    expect(again).toHaveValue('先停');
    await user.type(again, '一下');
    await user.keyboard('{Meta>}{Enter}{/Meta}');
    expect(await screen.findByText('已傳給 2 個任務')).toBeInTheDocument();
    // All went through: picking is over.
    await waitFor(() =>
      expect(within(rail).queryByRole('region', { name: '選取任務的動作' })).toBeNull(),
    );
  });

  it('closes several once confirmed, never discarding', async () => {
    const { user, rail, bar, taskNow } = await pick();
    await unfoldRail(rail, '停下了', user);
    await unfoldRail(rail, '待驗收', user);
    await user.click(within(rail).getByRole('checkbox', { name: '選取「停下了」全部' }));
    await user.click(within(rail).getByRole('checkbox', { name: '選取「待驗收」全部' }));
    await user.click(within(bar()).getByRole('button', { name: '關閉 2 個任務' }));
    expect(screen.queryByRole('menuitem', { name: /^丟掉/ })).toBeNull();
    await user.click(await screen.findByRole('menuitem', { name: /^接受/ }));
    const confirm = await screen.findByRole('alertdialog', { name: '收下並關閉 2 個任務？' });
    expect(taskNow('t00005').state).toBe('stopped');
    await user.click(within(confirm).getByRole('button', { name: '接受' }));
    await waitFor(() => {
      expect(taskNow('t00005').closed?.how).toBe('accepted');
      expect(taskNow('t00006').closed?.how).toBe('accepted');
    });
  });
});

describe('what the closed ones came to', () => {
  it('stays in sight under 已關閉 and lists one result at a time', async () => {
    const { user, rail } = await atWork();
    const results = await within(rail).findByRole('radiogroup', { name: '依結果篩選' });
    expect(
      within(results)
        .getAllByRole('radio')
        .map((chip) => chip.textContent),
    ).toEqual(['已合入工作分支11', '做完未驗收9', '關閉未合入3']);
    const closed = within(rail).getByRole('region', { name: '已關閉' });
    expect(head(rail, '已關閉')).toHaveAttribute('aria-expanded', 'false');

    // Pressed while folded, the group opens on what is done and not accepted, of the closed ones:
    // a task that is done and still open stands in its own group alone.
    await user.click(within(results).getByRole('radio', { name: /^做完未驗收/ }));
    expect(head(rail, '已關閉')).toHaveAttribute('aria-expanded', 'true');
    await waitFor(() => expect(rowsIn(rail, 'done')).toHaveLength(9));
    expect(closed.querySelector('[data-task-open="t00006"]')).toBeNull();
    expect(rail.querySelector('[data-task-open="t00006"]')).not.toBeNull();
    expect(rowOf(closed, 't00013')).toHaveTextContent('做完未驗收');

    await user.click(within(results).getByRole('radio', { name: /^已合入工作分支/ }));
    await waitFor(() => expect(rowsIn(rail, 'done')).toHaveLength(11));
    expect(rowOf(closed, 't00023')).toHaveTextContent('已合入工作分支');

    // Again: every closed one.
    await user.click(within(results).getByRole('radio', { name: /^已合入工作分支/ }));
    await waitFor(() => expect(rowsIn(rail, 'done')).toHaveLength(23));
  });
});
