import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { MapTestPage } from './mapTestPage';
import { TeamMapView } from './TeamMapView';

const SIGN_IN = '修正登入後 token 過期被登出的問題';

function setup(path = '/team?tab=map') {
  const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
  const result = renderWithProviders(<MapTestPage />, { route: '/team', path, connection });
  return {
    ...result,
    search: () => result.router.state.location.search as Record<string, unknown>,
    mark: (node: string) => result.container.querySelector(`g[data-node="${node}"]`) as Element,
    pill: (job: string) =>
      result.container.querySelector(
        `[data-node="task:${job}"][data-height]`,
      ) as HTMLElement | null,
  };
}

const outline = () => screen.getByRole('list', { name: '對話與它們的任務' });
const findOutline = () => screen.findByRole('list', { name: '對話與它們的任務' });
const goalButton = (name: RegExp) => within(outline()).getByRole('button', { name });

describe('the task map', () => {
  it('shows the busiest main account with its conversations as goals and their tasks', async () => {
    const { mark, unmount } = setup();
    expect(await screen.findByRole('region', { name: 'Work 的任務地圖' })).toBeInTheDocument();
    // Each conversation that handed tasks out is a goal, titled as the conversation list titles it.
    expect(
      await within(outline()).findByRole('button', {
        name: `${SIGN_IN}：2 個進行中 · 已完成 0/2`,
      }),
    ).toHaveAttribute('aria-expanded', 'false');
    expect(goalButton(/^其他任務：/)).toBeInTheDocument();
    expect(mark('task:t7k2a')).toHaveAttribute('data-family', 'running');
    expect(mark('task:ta3f9')).toHaveAttribute('data-family', 'failed');
    // Another main account's tasks wait behind the switcher.
    expect(mark('task:tq5s1')).toBeNull();
    expect(screen.getByRole('radio', { name: /Client A/ })).not.toBeChecked();
    unmount();
  });

  it('tells what a dot stands for on hover, without moving anything', async () => {
    const { mark, user, unmount } = setup();
    await waitFor(() => expect(mark('task:ta1x7')).not.toBeNull());
    await user.hover(mark('task:ta1x7'));
    const hint = await screen.findByText('按一下在「任務」開啟');
    const card = hint.parentElement?.parentElement as HTMLElement;
    expect(within(card).getByText('把 API 客戶端改成自動重試')).toBeInTheDocument();
    expect(within(card).getByText('Codex')).toBeInTheDocument();
    // The state wears the map's own tone for running work, not Claude's orange dots.
    expect(within(card).getByText('進行中')).toHaveAttribute('data-family', 'running');
    expect(within(card).getByText(/變更了 4 個檔案/)).toBeInTheDocument();
    await user.unhover(mark('task:ta1x7'));
    unmount();
  });

  it('opens a goal into pills when its planet is clicked, and closes with Escape', async () => {
    const { container, user, pill, unmount } = setup();
    const goal = await within(await findOutline()).findByRole('button', {
      name: new RegExp(`^${SIGN_IN}`),
    });
    const key = goal.getAttribute('data-outline') ?? '';
    await user.click(container.querySelector(`g[data-node="${key}"]`) as Element);
    expect(goal).toHaveAttribute('aria-expanded', 'true');
    expect(pill('t7k2a')).not.toBeNull();
    expect(within(outline()).getByRole('button', { name: /^修正登入頁的表單驗證/ })).toBeVisible();
    expect(screen.getByRole('button', { name: '回到總覽' })).toBeInTheDocument();
    await user.keyboard('{Escape}');
    expect(goal).toHaveAttribute('aria-expanded', 'false');
    expect(within(outline()).queryByRole('button', { name: /^修正登入頁的表單驗證/ })).toBeNull();
    unmount();
  });

  it('keeps only what reads at a glance when zoomed out, and brings the rest back closer', async () => {
    const { user, mark, unmount } = setup();
    const region = await screen.findByRole('region', { name: 'Work 的任務地圖' });
    await waitFor(() => expect(mark('task:ta1x7')).not.toBeNull());
    // A window this test has no size for fits the whole map as small as it goes.
    expect(region).toHaveAttribute('data-far');
    await user.click(mark('task:ta1x7').closest('section') as HTMLElement);
    for (let press = 0; press < 8; press += 1) await user.keyboard('+');
    await waitFor(() => expect(region).not.toHaveAttribute('data-far'), { timeout: 3000 });
    unmount();
  });

  it('opens a task in the task list with the task picked', async () => {
    const { mark, user, search, unmount } = setup();
    // Its dot may still be fading in: a hidden one takes no pointer.
    await waitFor(() =>
      expect((mark('task:ta1x7') as SVGElement | null)?.style.pointerEvents).toBe(''),
    );
    await user.click(mark('task:ta1x7'));
    await waitFor(() => expect(search()).toMatchObject({ tab: 'board', job: 'ta1x7' }));
    unmount();
  });

  it('puts things in place at once while the window is unseen, and eases them while seen', async () => {
    const { user, pill, unmount } = setup();
    const goal = await within(await findOutline()).findByRole('button', {
      name: new RegExp(`^${SIGN_IN}`),
    });
    await user.click(goal);
    // Seen: the pill has only begun to grow out of its dot.
    expect(Number(pill('t7k2a')?.style.opacity)).toBeLessThan(0.5);
    await user.click(goal);
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    window.dispatchEvent(new FocusEvent('blur'));
    const frames = vi.spyOn(window, 'requestAnimationFrame');
    await user.click(goal);
    expect(pill('t7k2a')?.style.opacity).toBe('1');
    expect(frames).not.toHaveBeenCalled();
    unmount();
  });

  it('switches to another main account, and remembers it', async () => {
    const { mark, user, unmount } = setup();
    await user.click(await screen.findByRole('radio', { name: /Client A/ }));
    expect(await screen.findByRole('region', { name: 'Client A 的任務地圖' })).toBeInTheDocument();
    await waitFor(() => expect(mark('task:tq5s1')).not.toBeNull());
    expect(mark('task:t7k2a')).toBeNull();
    unmount();
    const again = setup();
    expect(await screen.findByRole('region', { name: 'Client A 的任務地圖' })).toBeInTheDocument();
    again.unmount();
  });

  it('says calmly that there is nothing yet', async () => {
    const { unmount } = renderWithProviders(<TeamMapView jobs={[]} onOpenJob={() => {}} />);
    expect(await screen.findByRole('heading', { name: '還沒有任務' })).toBeInTheDocument();
    unmount();
  });
});
