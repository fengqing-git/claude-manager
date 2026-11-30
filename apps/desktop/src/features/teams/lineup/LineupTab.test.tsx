import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { teamIds } from '@/ipc/mock/teams/samples';
import { queryKeys } from '@/ipc/queryKeys';
import { useTeam } from '@/ipc/teamsQueries';
import type { Team } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LiveRegion } from '@/ui/LiveRegion';
import { LineupTab } from './LineupTab';

function Live() {
  const { data } = useTeam(teamIds.app);
  return (
    <>
      <LiveRegion />
      {data && <LineupTab team={data} />}
    </>
  );
}

afterEach(() => {
  vi.useRealTimers();
});

async function setup(prepare?: (connection: MockConnection) => Promise<void>) {
  const connection = createMockConnection({ live: false, latency: 0 });
  await prepare?.(connection);
  const original = connection.client.call.bind(connection.client);
  const call = vi.spyOn(connection.client, 'call');
  const view = renderWithProviders(<Live />, { connection, path: '/team?tab=lineup' });
  await screen.findByRole('region', { name: '監工' });
  return { ...view, call, original };
}

const lane = (name: string) => screen.getByRole('region', { name });
const card = (role: string, name: string) =>
  within(lane(role))
    .getAllByRole('button')
    .find(
      (button) =>
        button.dataset.seat !== undefined &&
        button.getAttribute('aria-label')?.startsWith(`${name}，`),
    ) as HTMLElement;
const teamOf = (view: Awaited<ReturnType<typeof setup>>) =>
  view.queryClient.getQueryData<Team[]>(['teams'])?.find((one) => one.id === teamIds.app);
const saves = (view: Awaited<ReturnType<typeof setup>>) =>
  view.call.mock.calls.filter(([method]) => method === 'teams.setMembers');

describe('陣容: lanes and cards', () => {
  it('draws a lane per role with its members in hand-over order', async () => {
    const view = await setup();
    const lead = lane('監工');
    const cards = within(lead)
      .getAllByRole('button')
      .filter((button) => button.dataset.seat !== undefined);
    expect(cards.map((button) => button.getAttribute('aria-label')?.split('，')[0])).toEqual([
      'Personal',
      'Research',
    ]);
    expect(cards[0]).toHaveAccessibleName(/^Personal，第 1 位，主持 2 個目標，/);
    expect(cards[1]).toHaveAccessibleName(/^Research，第 2 位，/);
    // The head says the role's default.
    expect(within(lane('程式設計')).getByText('預設 Opus 5.5 · 高')).toBeVisible();
    expect(within(lane('監工')).getByText('預設 Opus 5.5 · 極高')).toBeVisible();
    view.unmount();
  });

  it('greys what a member only follows from its role, and shows its own as its own', async () => {
    const view = await setup(async (mock) => {
      await mock.client.call('teams.setMembers', {
        team: teamIds.app,
        role: 'coding',
        members: [
          { worker: { account: ids.work }, concurrency: 3, model: 'sonnet' },
          { worker: { account: ids.research }, concurrency: 2 },
          { worker: { account: ids.clientA }, concurrency: 2 },
          { worker: { agent: 'a2cl' }, concurrency: 2 },
        ],
      });
    });
    expect(card('程式設計', 'Work')).toHaveAccessibleName(/Sonnet 5\.5 · 跟角色 高/);
    expect(card('程式設計', 'Research')).toHaveAccessibleName(/跟角色 Opus 5\.5 · 跟角色 高/);
    const work = within(card('程式設計', 'Work'));
    expect(work.getByText('Sonnet 5.5')).not.toHaveAttribute('data-inherited');
    expect(work.getByText('高')).toHaveAttribute('data-inherited');
    // A weekly reading of 100% reads as nearly spent; Work is at 58%.
    // Then what it is scored by in the role: Opus for the role's model, Sonnet for its own.
    expect(card('程式設計', 'Client A')).toHaveAccessibleName(
      /本週額度已用 100%，Claude，擅長架構、介面設計、前端、審查、除錯，成本高$/,
    );
    expect(card('程式設計', 'Work')).toHaveAccessibleName(
      /本週額度已用 58%，Claude，擅長後端、前端、測試、文件，成本中等$/,
    );
    view.unmount();
  });

  it('shows a role with nobody as a place to add the first member', async () => {
    const view = await setup();
    const product = lane('產品規劃');
    expect(within(product).getByText('還沒有成員')).toBeVisible();
    expect(within(product).getByText('「產品規劃」的任務會等到有人加入')).toBeVisible();
    expect(
      within(product).getByRole('button', { name: '加入「產品規劃」的成員' }),
    ).toHaveTextContent('拖帳號進來，或按這裡加入');
    view.unmount();
  });
});

describe('陣容: roles', () => {
  it('edits a role from its lane’s head, and adds one from the page’s head', async () => {
    const view = await setup();
    await view.user.click(
      within(lane('程式設計')).getByRole('button', { name: '編輯「程式設計」' }),
    );
    expect(await screen.findByRole('dialog', { name: '編輯「程式設計」' })).toBeVisible();
    await view.user.click(screen.getByRole('button', { name: '取消' }));
    await view.user.click(screen.getByRole('button', { name: '新增角色' }));
    expect(await screen.findByRole('dialog', { name: '新增角色' })).toBeVisible();
    view.unmount();
  });

  it('moves a role among the others and asks before deleting it; 監工 stays put', async () => {
    const view = await setup();
    await view.user.click(
      within(lane('產品規劃')).getByRole('button', { name: '「產品規劃」的其他動作' }),
    );
    await view.user.click(await screen.findByRole('menuitem', { name: '往下移' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.moveRole', {
        team: teamIds.app,
        role: 'product',
        before: 'ui_design',
      }),
    );
    await view.user.click(
      within(lane('產品規劃')).getByRole('button', { name: '「產品規劃」的其他動作' }),
    );
    await view.user.click(await screen.findByRole('menuitem', { name: '刪除角色…' }));
    const ask = await screen.findByRole('alertdialog', { name: '刪除「產品規劃」？' });
    await view.user.click(within(ask).getByRole('button', { name: '刪除角色' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.removeRole', {
        team: teamIds.app,
        role: 'product',
      }),
    );
    await view.user.click(within(lane('監工')).getByRole('button', { name: '「監工」的其他動作' }));
    const menu = await screen.findByRole('menu');
    expect(within(menu).queryByRole('menuitem', { name: '刪除角色…' })).toBeNull();
    view.unmount();
  });
});

describe('陣容: a member’s popover', () => {
  it('sets the member’s own model and effort, keeping every other member’s settings', async () => {
    const view = await setup();
    await view.user.click(card('程式設計', 'Work'));
    const popover = await screen.findByRole('dialog', { name: 'Work 在「程式設計」的設定' });
    expect(within(popover).getByText('在「程式設計」· 第 1 位接手')).toBeVisible();
    expect(within(popover).getByText('額度：5 小時 100%、本週 58%')).toBeVisible();
    expect(within(popover).getByRole('radio', { name: /^跟角色/ })).toBeChecked();
    await view.user.click(within(popover).getByRole('radio', { name: 'Sonnet 5.5' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setMembers', {
        team: teamIds.app,
        role: 'coding',
        members: [
          { worker: { account: ids.work }, concurrency: 3, model: 'sonnet' },
          { worker: { account: ids.research }, concurrency: 2 },
          { worker: { account: ids.clientA }, concurrency: 2 },
          { worker: { agent: 'a2cl' }, concurrency: 2 },
        ],
      }),
    );
    await view.user.click(within(popover).getByRole('radio', { name: '極高' }));
    await waitFor(() =>
      expect(saves(view).at(-1)?.[1]).toMatchObject({
        members: [{ worker: { account: ids.work }, model: 'sonnet', effort: 'xhigh' }, {}, {}, {}],
      }),
    );
    await view.user.click(within(popover).getByRole('button', { name: '改回跟角色（高）' }));
    await waitFor(() =>
      expect(saves(view).at(-1)?.[1]).toMatchObject({
        members: [{ worker: { account: ids.work }, concurrency: 3, model: 'sonnet' }, {}, {}, {}],
      }),
    );
    const last = saves(view).at(-1)?.[1] as { members: { effort?: string }[] } | undefined;
    expect(last?.members[0]).not.toHaveProperty('effort');
    await view.user.click(within(popover).getByRole('radio', { name: /^跟角色/ }));
    await waitFor(() =>
      expect(
        teamOf(view)?.roles.find((role) => role.id === 'coding')?.members[0],
      ).not.toHaveProperty('model'),
    );
    view.unmount();
  });

  it('keeps quick steps of concurrency as one change, and says the account’s total', async () => {
    const view = await setup();
    await view.user.click(card('監工', 'Personal'));
    const popover = await screen.findByRole('dialog', { name: 'Personal 在「監工」的設定' });
    expect(within(popover).getByText(/^Personal 沒有總數上限：這裡 2、UI 設計 2/)).toBeVisible();
    const more = within(popover).getByRole('button', { name: '增加一個' });
    await view.user.click(more);
    await view.user.click(more);
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setMembers', {
        team: teamIds.app,
        role: 'lead',
        members: [
          { worker: { account: ids.personal }, concurrency: 4 },
          { worker: { account: ids.research }, concurrency: 1 },
        ],
      }),
    );
    expect(saves(view)).toHaveLength(1);
    view.unmount();
  });

  it('closes from its close button, not only from Escape or a click outside', async () => {
    const view = await setup();
    await view.user.click(card('程式設計', 'Work'));
    const popover = await screen.findByRole('dialog', { name: 'Work 在「程式設計」的設定' });
    await view.user.click(within(popover).getByRole('button', { name: '關閉' }));
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Work 在「程式設計」的設定' })).toBeNull(),
    );
  });

  it('moves a member later in the order and announces where it went', async () => {
    const view = await setup();
    await view.user.click(card('程式設計', 'Work'));
    const popover = await screen.findByRole('dialog', { name: 'Work 在「程式設計」的設定' });
    expect(within(popover).getByRole('button', { name: '往前' })).toBeDisabled();
    await view.user.click(within(popover).getByRole('button', { name: '往後' }));
    await waitFor(() =>
      expect(saves(view).at(-1)?.[1]).toMatchObject({
        role: 'coding',
        members: [
          { worker: { account: ids.research } },
          { worker: { account: ids.work } },
          { worker: { account: ids.clientA } },
          { worker: { agent: 'a2cl' } },
        ],
      }),
    );
    const moved = document.querySelector<HTMLElement>(
      '[data-lane-drop="coding"] [aria-label^="Work，"]',
    );
    expect(moved).toHaveAccessibleName(/^Work，第 2 位/);
    view.unmount();
  });

  it('pauses the member everywhere, and takes it out of the role with a way back', async () => {
    const view = await setup();
    await view.user.click(card('測試', 'Goose'));
    const popover = await screen.findByRole('dialog', { name: 'Goose 在「測試」的設定' });
    await view.user.click(within(popover).getByRole('switch', { name: '暫停 Goose' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.holdWorker', {
        worker: { agent: 'a4gs' },
        isHeld: true,
      }),
    );
    await view.user.click(within(popover).getByRole('button', { name: '移出測試' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setMembers', {
        team: teamIds.app,
        role: 'testing',
        members: [],
      }),
    );
    expect(await screen.findByText('已把 Goose 移出「測試」')).toBeVisible();
    await view.user.click(screen.getByRole('button', { name: '復原' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setMembers', {
        team: teamIds.app,
        role: 'testing',
        members: [{ worker: { agent: 'a4gs' }, concurrency: 1 }],
      }),
    );
    view.unmount();
  });

  it('offers an agent its own models, and says so quietly when it offers none', async () => {
    const view = await setup();
    await view.user.click(card('調研', 'Codex'));
    const codex = await screen.findByRole('dialog', { name: 'Codex 在「調研」的設定' });
    expect(await within(codex).findByRole('radio', { name: /^agent 預設/ })).toBeChecked();
    await view.user.keyboard('{Escape}');
    await view.user.click(card('測試', 'Goose'));
    const goose = await screen.findByRole('dialog', { name: 'Goose 在「測試」的設定' });
    expect(
      await within(goose).findByText('這個 agent 沒有可以從這裡設定的模型，照它自己的設定執行。'),
    ).toBeVisible();
    expect(within(goose).queryByRole('radiogroup', { name: 'Goose 的推理強度' })).toBeNull();
    view.unmount();
  });

  it('opens the member’s live view in the address', async () => {
    const view = await setup();
    await view.user.click(card('程式設計', 'Work'));
    const popover = await screen.findByRole('dialog', { name: 'Work 在「程式設計」的設定' });
    await view.user.click(within(popover).getByRole('button', { name: '看即時對話' }));
    await waitFor(() =>
      expect(view.router.state.location.search).toMatchObject({ who: `account:${ids.work}` }),
    );
    view.unmount();
  });
});

describe('陣容: adding members', () => {
  it('adds an account through the lane’s 「＋」 menu', async () => {
    const view = await setup();
    await view.user.click(within(lane('測試')).getByRole('button', { name: '加入「測試」的成員' }));
    const menu = await screen.findByRole('menu', { name: '加入「測試」的成員' });
    expect(within(menu).queryByRole('menuitem', { name: 'Goose' })).toBeNull();
    await view.user.click(within(menu).getByRole('menuitem', { name: 'Personal' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setMembers', {
        team: teamIds.app,
        role: 'testing',
        members: [
          { worker: { agent: 'a4gs' }, concurrency: 1 },
          { worker: { account: ids.personal }, concurrency: 2 },
        ],
      }),
    );
    view.unmount();
  });

  it('lets 監工 take accounts only', async () => {
    const view = await setup();
    await view.user.click(within(lane('監工')).getByRole('button', { name: '加入「監工」的成員' }));
    const menu = await screen.findByRole('menu', { name: '加入「監工」的成員' });
    expect(within(menu).getByRole('menuitem', { name: 'Work' })).toBeVisible();
    expect(within(menu).queryByRole('menuitem', { name: 'Codex' })).toBeNull();
    expect(within(menu).queryByText('這台電腦上的 agent')).toBeNull();
    view.unmount();
  });

  it('adds what the dock carries onto a lane, and says so', async () => {
    const view = await setup();
    const target = lane('產品規劃');
    const chip = within(screen.getByRole('region', { name: '帳號與 agent' })).getByRole('button', {
      name: /^Codex，/,
    });
    const elementFromPoint = vi.fn(() => target);
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: elementFromPoint,
    });
    fireEvent.pointerDown(chip, { pointerId: 7, button: 0, clientX: 10, clientY: 10 });
    act(() => {
      window.dispatchEvent(
        new PointerEvent('pointermove', { pointerId: 7, buttons: 1, clientX: 60, clientY: -300 }),
      );
    });
    expect(within(target).getByText('放開就加入「產品規劃」')).toBeVisible();
    act(() => {
      window.dispatchEvent(
        new PointerEvent('pointerup', { pointerId: 7, clientX: 60, clientY: -300 }),
      );
    });
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setMembers', {
        team: teamIds.app,
        role: 'product',
        members: [{ worker: { agent: 'a1cx' }, concurrency: 1 }],
      }),
    );
    expect(await screen.findByText('已把 Codex 加入「產品規劃」')).toBeInTheDocument();
    view.unmount();
  });

  it('refuses an agent dropped on 監工 and one already in the role', async () => {
    const view = await setup();
    const lead = lane('監工');
    const chip = within(screen.getByRole('region', { name: '帳號與 agent' })).getByRole('button', {
      name: /^Codex，/,
    });
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: () => lead,
    });
    fireEvent.pointerDown(chip, { pointerId: 8, button: 0, clientX: 10, clientY: 10 });
    act(() => {
      window.dispatchEvent(
        new PointerEvent('pointermove', { pointerId: 8, buttons: 1, clientX: 40, clientY: -400 }),
      );
    });
    expect(within(lead).getByText('監工只能是帳號')).toBeVisible();
    act(() => {
      window.dispatchEvent(
        new PointerEvent('pointerup', { pointerId: 8, clientX: 40, clientY: -400 }),
      );
    });
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(saves(view)).toHaveLength(0);
    view.unmount();
  });

  it('puts a carried chip back on Escape', async () => {
    const view = await setup();
    const target = lane('產品規劃');
    const chip = within(screen.getByRole('region', { name: '帳號與 agent' })).getByRole('button', {
      name: /^Codex，/,
    });
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: () => target,
    });
    fireEvent.pointerDown(chip, { pointerId: 9, button: 0, clientX: 10, clientY: 10 });
    act(() => {
      window.dispatchEvent(
        new PointerEvent('pointermove', { pointerId: 9, buttons: 1, clientX: 50, clientY: -300 }),
      );
    });
    expect(within(target).getByText('放開就加入「產品規劃」')).toBeVisible();
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    });
    expect(within(target).queryByText('放開就加入「產品規劃」')).toBeNull();
    act(() => {
      window.dispatchEvent(
        new PointerEvent('pointerup', { pointerId: 9, clientX: 50, clientY: -300 }),
      );
    });
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(saves(view)).toHaveLength(0);
    view.unmount();
  });

  it('adds from a dock chip’s own menu, the roles it already sits in left out', async () => {
    const view = await setup();
    const chip = within(screen.getByRole('region', { name: '帳號與 agent' })).getByRole('button', {
      name: 'Personal，在監工、UI 設計',
    });
    await view.user.click(chip);
    const menu = await screen.findByRole('menu');
    expect(within(menu).getByRole('menuitem', { name: '監工（已加入）' })).toHaveAttribute(
      'aria-disabled',
      'true',
    );
    await view.user.click(within(menu).getByRole('menuitem', { name: '文件撰寫' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setMembers', {
        team: teamIds.app,
        role: 'docs',
        members: [{ worker: { account: ids.personal }, concurrency: 2 }],
      }),
    );
    view.unmount();
  });
});

/** Carries a dock chip onto a lane with the pointer, as a person would. */
function carry(chip: HTMLElement, target: HTMLElement, pointerId: number) {
  Object.defineProperty(document, 'elementFromPoint', {
    configurable: true,
    value: () => target,
  });
  fireEvent.pointerDown(chip, { pointerId, button: 0, buttons: 1, clientX: 10, clientY: 10 });
  act(() => {
    window.dispatchEvent(
      new PointerEvent('pointermove', { pointerId, buttons: 1, clientX: 60, clientY: -300 }),
    );
  });
  return {
    drop() {
      act(() => {
        window.dispatchEvent(
          new PointerEvent('pointerup', { pointerId, clientX: 60, clientY: -300 }),
        );
      });
    },
  };
}

const dockChip = (name: RegExp | string) =>
  within(screen.getByRole('region', { name: '帳號與 agent' })).getByRole('button', { name });

describe('陣容: drags end cleanly', () => {
  it('opens a chip’s menu on the very next press after a drop on a lane', async () => {
    const view = await setup();
    carry(dockChip(/^Codex，/), lane('產品規劃'), 21).drop();
    await waitFor(() => expect(saves(view)).toHaveLength(1));
    await view.user.click(dockChip(/^Codex，/));
    expect(await screen.findByRole('menu')).toBeVisible();
    view.unmount();
  });

  it('opens a chip’s menu on the next press after Escape put it back', async () => {
    const view = await setup();
    carry(dockChip(/^Codex，/), lane('產品規劃'), 22);
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    });
    await view.user.click(dockChip(/^Codex，/));
    expect(await screen.findByRole('menu')).toBeVisible();
    expect(saves(view)).toHaveLength(0);
    view.unmount();
  });

  it('opens a card on the next press after the card was dragged', async () => {
    const view = await setup();
    const work = card('程式設計', 'Work');
    fireEvent.pointerDown(work, { pointerId: 31, button: 0, buttons: 1, clientX: 10, clientY: 10 });
    act(() => {
      window.dispatchEvent(
        new PointerEvent('pointermove', { pointerId: 31, buttons: 1, clientX: 40, clientY: 12 }),
      );
    });
    act(() => {
      window.dispatchEvent(
        new PointerEvent('pointerup', { pointerId: 31, clientX: 40, clientY: 12 }),
      );
    });
    await new Promise((resolve) => setTimeout(resolve, 10));
    await view.user.click(card('程式設計', 'Work'));
    expect(await screen.findByRole('dialog', { name: 'Work 在「程式設計」的設定' })).toBeVisible();
    view.unmount();
  });

  it('lets go when the release was lost or the window went away', async () => {
    const view = await setup();
    const target = lane('產品規劃');
    carry(dockChip(/^Codex，/), target, 23);
    act(() => {
      window.dispatchEvent(
        new PointerEvent('pointermove', { pointerId: 23, buttons: 0, clientX: 70, clientY: -300 }),
      );
    });
    expect(within(target).queryByText('放開就加入「產品規劃」')).toBeNull();
    carry(dockChip(/^Codex，/), target, 24);
    expect(within(target).getByText('放開就加入「產品規劃」')).toBeVisible();
    act(() => {
      window.dispatchEvent(new Event('blur'));
    });
    expect(within(target).queryByText('放開就加入「產品規劃」')).toBeNull();
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(saves(view)).toHaveLength(0);
    view.unmount();
  });

  it('says so when the same one is dropped again before the first add is kept', async () => {
    const view = await setup();
    let land: () => void = () => undefined;
    view.call.mockImplementation((async (method: string, params: never) => {
      if (method === 'teams.setMembers') await new Promise<void>((resolve) => (land = resolve));
      return view.original(method as never, params);
    }) as never);
    carry(dockChip(/^Codex，/), lane('產品規劃'), 25).drop();
    await waitFor(() => expect(saves(view)).toHaveLength(1));
    // The lane already shows Codex: a second drop is refused out loud, not silently.
    carry(dockChip(/^Codex，/), lane('產品規劃'), 26);
    expect(within(lane('產品規劃')).getByText('Codex 已在「產品規劃」')).toBeVisible();
    carry(dockChip(/^Codex，/), lane('產品規劃'), 26).drop();
    expect(await screen.findByText('Codex 已在「產品規劃」')).toBeInTheDocument();
    act(() => land());
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(saves(view)).toHaveLength(1);
    view.unmount();
  });
});

describe('陣容: quick edits keep every change', () => {
  it('keeps edits made while a save is held open, and shows them throughout', async () => {
    const view = await setup();
    let land: () => void = () => undefined;
    let isFirst = true;
    view.call.mockImplementation((async (method: string, params: never) => {
      if (method === 'teams.setMembers' && isFirst) {
        isFirst = false;
        await new Promise<void>((resolve) => (land = resolve));
      }
      return view.original(method as never, params);
    }) as never);
    await view.user.click(card('程式設計', 'Work'));
    const popover = await screen.findByRole('dialog', { name: 'Work 在「程式設計」的設定' });
    await view.user.click(within(popover).getByRole('radio', { name: 'Sonnet 5.5' }));
    await waitFor(() => expect(saves(view)).toHaveLength(1));
    // While that save is on its way: a step and another model.
    await view.user.click(within(popover).getByRole('button', { name: '增加一個' }));
    await view.user.click(within(popover).getByRole('radio', { name: 'Haiku 5.5' }));
    act(() => land());
    // The first reply does not take back what came after it.
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(within(popover).getByRole('radio', { name: 'Haiku 5.5' })).toBeChecked();
    expect(within(popover).getByRole('textbox', { name: /同時進行的任務數/ })).toHaveValue('4');
    await waitFor(() =>
      expect(saves(view).at(-1)?.[1]).toMatchObject({
        members: [{ worker: { account: ids.work }, concurrency: 4, model: 'haiku' }, {}, {}, {}],
      }),
    );
    await waitFor(() =>
      expect(teamOf(view)?.roles.find((role) => role.id === 'coding')?.members[0]).toMatchObject({
        concurrency: 4,
        model: 'haiku',
      }),
    );
    expect(within(popover).getByRole('radio', { name: 'Haiku 5.5' })).toBeChecked();
    view.unmount();
  });

  it('keeps a change on its own role when another role is changed before it is kept', async () => {
    const view = await setup();
    let land: () => void = () => undefined;
    let isFirst = true;
    view.call.mockImplementation((async (method: string, params: never) => {
      if (method === 'teams.setMembers' && isFirst) {
        isFirst = false;
        await new Promise<void>((resolve) => (land = resolve));
      }
      return view.original(method as never, params);
    }) as never);
    await view.user.click(card('監工', 'Personal'));
    let popover = await screen.findByRole('dialog', { name: 'Personal 在「監工」的設定' });
    await view.user.click(within(popover).getByRole('button', { name: '往後' }));
    await waitFor(() => expect(saves(view)).toHaveLength(1));
    await view.user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await view.user.click(card('UI 設計', 'Personal'));
    popover = await screen.findByRole('dialog', { name: 'Personal 在「UI 設計」的設定' });
    await view.user.click(within(popover).getByRole('radio', { name: 'Opus 5.5' }));
    act(() => land());
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setMembers', {
        team: teamIds.app,
        role: 'ui_design',
        members: [{ worker: { account: ids.personal }, concurrency: 2, model: 'opus' }],
      }),
    );
    await waitFor(() =>
      expect(
        teamOf(view)
          ?.roles.find((role) => role.id === 'lead')
          ?.members.map((member) => member.name),
      ).toEqual(['Research', 'Personal']),
    );
    view.unmount();
  });

  it('keeps each assignment’s own concurrency: the same account in another role stays', async () => {
    const view = await setup();
    await view.user.click(card('監工', 'Personal'));
    const popover = await screen.findByRole('dialog', { name: 'Personal 在「監工」的設定' });
    await view.user.click(within(popover).getByRole('button', { name: '增加一個' }));
    const concurrencyOf = (role: string) =>
      teamOf(view)
        ?.roles.find((entry) => entry.id === role)
        ?.members.find((member) => member.name === 'Personal')?.concurrency;
    await waitFor(() => expect(concurrencyOf('lead')).toBe(3));
    expect(concurrencyOf('ui_design')).toBe(2);
    view.unmount();
  });

  it('puts back only the member an undo is for, among the members as they are now', async () => {
    const view = await setup();
    const removeMember = async (name: string) => {
      await view.user.click(card('程式設計', name));
      const popover = await screen.findByRole('dialog', { name: `${name} 在「程式設計」的設定` });
      await view.user.click(within(popover).getByRole('button', { name: '移出程式設計' }));
    };
    await removeMember('Research');
    const toast = (await screen.findByText('已把 Research 移出「程式設計」')).closest(
      '[role="alertdialog"]',
    ) as HTMLElement;
    await removeMember('Client A');
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setMembers', {
        team: teamIds.app,
        role: 'coding',
        members: [
          { worker: { account: ids.work }, concurrency: 3 },
          { worker: { agent: 'a2cl' }, concurrency: 2 },
        ],
      }),
    );
    await view.user.click(within(toast).getByRole('button', { name: '復原' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setMembers', {
        team: teamIds.app,
        role: 'coding',
        members: [
          { worker: { account: ids.work }, concurrency: 3 },
          { worker: { account: ids.research }, concurrency: 2 },
          { worker: { agent: 'a2cl' }, concurrency: 2 },
        ],
      }),
    );
    view.unmount();
  });
});

describe('陣容: agents', () => {
  it('names an agent’s models in its own words once read', async () => {
    const view = await setup();
    expect(card('調研', 'Codex')).toHaveAccessibleName(/gpt-5\.5-codex/);
    await view.user.click(card('調研', 'Codex'));
    await screen.findByRole('dialog', { name: 'Codex 在「調研」的設定' });
    await view.user.keyboard('{Escape}');
    await waitFor(() => expect(card('調研', 'Codex')).toHaveAccessibleName(/GPT-5\.5-Codex/));
    view.unmount();
  });

  it('lets go of an agent’s own model and effort when its choices cannot be read', async () => {
    const view = await setup(async (mock) => {
      await mock.client.call('teams.setMembers', {
        team: teamIds.app,
        role: 'research',
        members: [{ worker: { agent: 'a1cx' }, concurrency: 1, model: 'gpt-5.5', effort: 'low' }],
      });
    });
    const real = view.original;
    view.call.mockImplementation((async (method: string, params: never) => {
      const result = await real(method as never, params);
      // Codex is no longer on this computer.
      return method === 'team.agents'
        ? (result as { id: string }[]).filter((agent) => agent.id !== 'a1cx')
        : result;
    }) as never);
    await view.queryClient.invalidateQueries({ queryKey: queryKeys.teamAgents });
    await view.user.click(card('調研', 'Codex'));
    const popover = await screen.findByRole('dialog', { name: 'Codex 在「調研」的設定' });
    expect(await within(popover).findByText(/這台電腦上找不到這個 agent/)).toBeVisible();
    await view.user.click(within(popover).getByRole('button', { name: '改回 agent 預設' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setMembers', {
        team: teamIds.app,
        role: 'research',
        members: [{ worker: { agent: 'a1cx' }, concurrency: 1 }],
      }),
    );
    view.unmount();
  });
});

describe('陣容: the role in the address', () => {
  it('lights the role once and lets the address go of it', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const view = renderWithProviders(<Live />, {
      connection,
      path: '/team?tab=lineup&role=testing',
      route: '/team',
    });
    await screen.findByRole('region', { name: '測試' });
    await waitFor(() => expect(lane('測試')).toHaveAttribute('data-highlight'));
    // Once the light fades, the address lets go of it: the team changing never brings it back.
    await waitFor(() => expect(view.router.state.location.search).not.toHaveProperty('role'), {
      timeout: 3000,
    });
    expect(lane('測試')).not.toHaveAttribute('data-highlight');
    view.unmount();
  });
});
