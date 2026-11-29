import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { MapTestPage } from './mapTestPage';

const SIGN_IN = '修正登入後 token 過期被登出的問題';
const SIGN_IN_KEY = 'goal:00000000-0000-4000-8000-000000000001';

function setup() {
  const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
  const result = renderWithProviders(<MapTestPage />, {
    route: '/team',
    path: '/team?tab=map',
    connection,
  });
  const mark = (node: string) =>
    result.container.querySelector(`g[data-node="${node}"]`) as Element;
  const scale = () => {
    const transform = result.container.querySelector('svg > g')?.getAttribute('transform') ?? '';
    return Number(/scale\(([\d.]+)\)/.exec(transform)?.[1] ?? Number.NaN);
  };
  return {
    ...result,
    mark,
    scale,
    search: () => result.router.state.location.search as Record<string, unknown>,
  };
}

const outline = () => screen.getByRole('list', { name: '對話與它們的任務' });
const signInGoal = async () =>
  within(await screen.findByRole('list', { name: '對話與它們的任務' })).findByRole('button', {
    name: new RegExp(`^${SIGN_IN}`),
  });
/** Waits until a mark has grown in and takes the pointer. */
const shown = async (find: () => Element | null) => {
  await waitFor(() => {
    const element = find() as SVGElement | null;
    expect(element).not.toBeNull();
    expect(element?.style.pointerEvents).not.toBe('none');
  });
  return find() as Element;
};
const press = (target: Element, at: { x: number; y: number }) => {
  fireEvent.pointerDown(target, { button: 0, buttons: 1, clientX: at.x, clientY: at.y });
};

describe('the task map under the hand and the keyboard', () => {
  it('hands the focus back to the goal when the focused task goes, and Escape still closes', async () => {
    const { user, connection, unmount } = setup();
    const goal = await signInGoal();
    await user.click(goal);
    const task = within(outline()).getByRole('button', { name: /^修正登入頁的表單驗證/ });
    act(() => task.focus());
    await act(() =>
      connection.client.call('team.delete', {
        jobs: ['t7k2a'],
        cancel: true,
        clean: false,
        force: false,
      }),
    );
    await waitFor(() => expect(document.activeElement).toBe(goal));
    await user.keyboard('{Escape}');
    expect(goal).toHaveAttribute('aria-expanded', 'false');
    unmount();
  });

  it('puts the focus on the goal it closes when Back is pressed', async () => {
    const { user, unmount } = setup();
    const goal = await signInGoal();
    await user.click(goal);
    await user.click(screen.getByRole('button', { name: '回到總覽' }));
    expect(goal).toHaveAttribute('aria-expanded', 'false');
    expect(document.activeElement).toBe(goal);
    unmount();
  });

  it('keeps the goals out of sight out of the tab order while one is open', async () => {
    const { user, unmount } = setup();
    const goal = await signInGoal();
    await user.click(goal);
    const others = within(outline())
      .getAllByRole('button')
      .filter(
        (button) => button.getAttribute('data-outline')?.startsWith('goal:') && button !== goal,
      );
    expect(others.length).toBeGreaterThan(0);
    for (const other of others) expect(other).toHaveAttribute('tabindex', '-1');
    unmount();
  });

  it('pans instead of opening when a press moves, and does nothing when a press is cancelled', async () => {
    const { mark, scale, search, unmount } = setup();
    await signInGoal();
    await shown(() => mark(SIGN_IN_KEY));
    const section = screen.getByRole('region', { name: 'Work 的任務地圖' });
    const transform = () => section.querySelector('svg > g')?.getAttribute('transform');
    const before = transform();
    press(mark(SIGN_IN_KEY), { x: 100, y: 100 });
    fireEvent.pointerMove(section, { buttons: 1, clientX: 160, clientY: 140 });
    fireEvent.pointerUp(section, { button: 0, buttons: 0, clientX: 160, clientY: 140 });
    expect(transform()).not.toBe(before);
    expect(Number.isFinite(scale())).toBe(true);
    expect(
      within(outline()).getByRole('button', { name: new RegExp(`^${SIGN_IN}`) }),
    ).toHaveAttribute('aria-expanded', 'false');
    press(mark('task:ta1x7'), { x: 50, y: 50 });
    fireEvent.pointerCancel(section);
    await new Promise((done) => setTimeout(done, 20));
    expect(search().tab).toBe('map');
    unmount();
  });

  it('counts a double click on a planet once', async () => {
    const { mark, unmount } = setup();
    await signInGoal();
    await shown(() => mark(SIGN_IN_KEY));
    for (let click = 0; click < 2; click += 1) {
      press(mark(SIGN_IN_KEY), { x: 100, y: 100 });
      fireEvent.pointerUp(mark(SIGN_IN_KEY), { button: 0, buttons: 0, clientX: 100, clientY: 100 });
    }
    expect(
      within(outline()).getByRole('button', { name: new RegExp(`^${SIGN_IN}`) }),
    ).toHaveAttribute('aria-expanded', 'true');
    unmount();
  });

  it('zooms by ⌘/Ctrl and scroll and by pinch gestures, never both at once', async () => {
    const { mark, scale, unmount } = setup();
    await waitFor(() => expect(mark(SIGN_IN_KEY)).not.toBeNull());
    const section = screen.getByRole('region', { name: 'Work 的任務地圖' });
    const start = scale();
    fireEvent.wheel(section, { ctrlKey: true, deltaY: -200 });
    const zoomed = scale();
    expect(zoomed).toBeGreaterThan(start);
    const gesture = (type: string, value: number) => {
      const event = new Event(type, { bubbles: true, cancelable: true });
      Object.defineProperty(event, 'scale', { value });
      section.dispatchEvent(event);
    };
    gesture('gesturestart', 1);
    gesture('gesturechange', 1.5);
    expect(scale()).toBeCloseTo(zoomed * 1.5, 3);
    const pinched = scale();
    // WebKit may send the same pinch as ctrl-wheel events too: they are not counted twice.
    fireEvent.wheel(section, { ctrlKey: true, deltaY: -200 });
    expect(scale()).toBe(pinched);
    gesture('gestureend', 1.5);
    fireEvent.wheel(section, { ctrlKey: true, deltaY: 200 });
    expect(scale()).toBeLessThan(pinched);
    unmount();
  });

  it('drops a hover card once the view moves under a still pointer', async () => {
    const { mark, user, unmount } = setup();
    await user.hover(await shown(() => mark('task:ta1x7')));
    expect(await screen.findByText('按一下在「任務」開啟')).toBeInTheDocument();
    fireEvent.wheel(screen.getByRole('region', { name: 'Work 的任務地圖' }), { deltaY: 80 });
    await waitFor(() => expect(screen.queryByText('按一下在「任務」開啟')).toBeNull());
    unmount();
  });

  it('keeps the focus on the account switcher as the keyboard changes account', async () => {
    const { user, unmount } = setup();
    const work = await screen.findByRole('radio', { name: /^Work/ });
    act(() => work.focus());
    await user.keyboard('{ArrowRight}');
    expect(await screen.findByRole('region', { name: 'Client A 的任務地圖' })).toBeInTheDocument();
    expect(document.activeElement).toBe(screen.getByRole('radio', { name: /^Client A/ }));
    unmount();
  });
});
