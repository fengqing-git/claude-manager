import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { goalIds, type MockCrew } from '@/ipc/mock/crew';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from '../../CrewPage';
import { crewMock, findLead, findRail } from '../../crewTestKit';
import { resetReplies } from './useReplies';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  resetReplies();
  dispose?.();
  dispose = null;
});

/** The lead of 「0.1.47 發布前檢查」 opened 「Windows 安裝程式簽章」, and the person was told. */
function told(crew: MockCrew, from = '0.1.47 發布前檢查') {
  const at = new Date(crew.runtime.now() - 60_000).toISOString();
  crew.goal(goalIds.signing).asks = [
    { id: 'k00009', goal: goalIds.signing, kind: 'new_goal', text: from, at },
  ];
}

async function open(arrange: (crew: MockCrew) => void = told) {
  const { connection, crew } = crewMock();
  arrange(crew);
  dispose = connection.dispose;
  const call = vi.spyOn(connection.client, 'call');
  const rendered = renderWithProviders(<CrewPage />, {
    path: `/team?goal=${goalIds.signIn}`,
    route: '/team',
    connection,
  });
  const rail = await findRail();
  const tray = await within(rail).findByRole('region', { name: /^等你決定，/ });
  const card = await within(tray).findByRole('article', { name: '新目標：Windows 安裝程式簽章' });
  const gone = () =>
    waitFor(() => expect(within(rail).queryByRole('article', { name: /^新目標：/ })).toBeNull());
  return { ...rendered, crew, call, card, gone };
}

const notice = { goal: goalIds.signing, ask: 'k00009' };

async function findToast(title: string) {
  const toasts = await screen.findByRole('region', { name: /通知|Notifications/ });
  const toast = (await within(toasts).findByText(title)).closest('[role="alertdialog"]');
  if (!(toast instanceof HTMLElement)) throw new Error('no toast');
  return within(toast);
}

describe('a goal a 駕駛員 opened', () => {
  it('names the goal, and whose lead opened it', async () => {
    const { card } = await open();
    expect(card).toHaveTextContent('Windows 安裝程式簽章');
    expect(card).toHaveTextContent('「0.1.47 發布前檢查」的駕駛員開了新目標');
  });

  it('quotes a title that has corner quotes of its own', async () => {
    const { card } = await open((crew) => told(crew, '「舊」版發布'));
    expect(card).toHaveTextContent('「『舊』版發布」的駕駛員開了新目標');
  });

  it('opens the goal, which settles the notice', async () => {
    const { user, call, card, gone } = await open();
    await user.click(within(card).getByRole('button', { name: '打開' }));
    expect(await findLead('Windows 安裝程式簽章')).toBeInTheDocument();
    expect(call).toHaveBeenCalledWith('crew.dismissAsk', notice);
    await gone();
  });

  it('is only taken note of', async () => {
    const { user, call, card, gone, crew } = await open();
    await user.click(within(card).getByRole('button', { name: '知道了' }));
    expect(call).toHaveBeenCalledWith('crew.dismissAsk', notice);
    await gone();
    expect(crew.goal(goalIds.signing).asks).toBeUndefined();
  });

  it('archives the goal at once, and the toast’s 復原 brings it back', async () => {
    const { user, call, card, gone, crew } = await open();
    await user.click(within(card).getByRole('button', { name: '封存' }));
    expect(call).toHaveBeenCalledWith('crew.updateGoal', {
      goal: goalIds.signing,
      isArchived: true,
    });
    await gone();
    expect(crew.goal(goalIds.signing).isArchived).toBe(true);
    const toast = await findToast('已封存');
    expect(toast.getByText('Windows 安裝程式簽章')).toBeInTheDocument();
    await user.click(toast.getByRole('button', { name: '復原' }));
    expect(call).toHaveBeenCalledWith('crew.updateGoal', {
      goal: goalIds.signing,
      isArchived: false,
    });
    await waitFor(() => expect(crew.goal(goalIds.signing).isArchived).toBeUndefined());
    expect(crew.goal(goalIds.signing).asks).toBeUndefined();
  });

  it('says so when 復原 cannot bring it back', async () => {
    const { user, card, gone, crew } = await open();
    await user.click(within(card).getByRole('button', { name: '封存' }));
    await gone();
    const toast = await findToast('已封存');
    // Gone meanwhile, as when its project was deleted.
    crew.goals = crew.goals.filter((goal) => goal.id !== goalIds.signing);
    await user.click(toast.getByRole('button', { name: '復原' }));
    await waitFor(() =>
      expect(toastQueue.visibleToasts.some((shown) => shown.content.tone === 'error')).toBe(true),
    );
  });
});

describe('renaming it in place', () => {
  const field = (card: HTMLElement) => within(card).getByRole('textbox', { name: '目標名稱' });

  it('saves the new name by Return, as one line', async () => {
    const { user, call, card, gone, crew } = await open();
    await user.click(within(card).getByRole('button', { name: '改名' }));
    expect(field(card)).toHaveFocus();
    expect(field(card)).toHaveValue('Windows 安裝程式簽章');
    await user.clear(field(card));
    await user.type(field(card), '  安裝程式簽章   與公證 {Enter}');
    expect(call).toHaveBeenCalledWith('crew.updateGoal', {
      goal: goalIds.signing,
      title: '安裝程式簽章 與公證',
    });
    await gone();
    expect(crew.goal(goalIds.signing).title).toBe('安裝程式簽章 與公證');
    expect(crew.goal(goalIds.signing).asks).toBeUndefined();
  });

  it('says what name it can’t take, and sends none', async () => {
    const { user, call, card } = await open();
    await user.click(within(card).getByRole('button', { name: '改名' }));
    await user.clear(field(card));
    expect(within(card).queryByText('取個名字吧')).toBeNull();
    await user.click(within(card).getByRole('button', { name: '儲存' }));
    expect(within(card).getByText('取個名字吧')).toBeInTheDocument();
    await user.click(field(card));
    await user.paste('長'.repeat(81));
    expect(within(card).getByText('名字最多 80 個字')).toBeInTheDocument();
    await user.keyboard('{Enter}');
    await user.keyboard('{Backspace}');
    expect(within(card).queryByText('名字最多 80 個字')).toBeNull();
    expect(call).not.toHaveBeenCalledWith('crew.updateGoal', expect.anything());
  });

  it('puts the title back by Escape, the keyboard back on 改名', async () => {
    const { user, call, card } = await open();
    await user.click(within(card).getByRole('button', { name: '改名' }));
    await user.type(field(card), '之二');
    await user.keyboard('{Escape}');
    expect(within(card).queryByRole('textbox', { name: '目標名稱' })).toBeNull();
    expect(within(card).getByRole('button', { name: '改名' })).toHaveFocus();
    expect(card).toHaveTextContent('Windows 安裝程式簽章');
    await user.click(within(card).getByRole('button', { name: '改名' }));
    expect(field(card)).toHaveValue('Windows 安裝程式簽章');
    expect(call).not.toHaveBeenCalledWith('crew.updateGoal', expect.anything());
  });

  it('closes without a call when the name stays as it was', async () => {
    const { user, call, card } = await open();
    await user.click(within(card).getByRole('button', { name: '改名' }));
    await user.keyboard('{Enter}');
    expect(within(card).queryByRole('textbox', { name: '目標名稱' })).toBeNull();
    expect(call).not.toHaveBeenCalledWith('crew.updateGoal', expect.anything());
    expect(screen.getByRole('article', { name: '新目標：Windows 安裝程式簽章' })).toBe(card);
  });
});
