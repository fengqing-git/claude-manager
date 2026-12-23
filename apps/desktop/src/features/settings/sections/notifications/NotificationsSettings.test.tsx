import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { SettingsPage } from '@/features/settings/SettingsPage';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import type { Preferences, SetDeskQuiet } from '@/ipc/types';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { NotificationsSettings } from './NotificationsSettings';

const MINUTE = 60_000;

type Call = (method: string, params: unknown) => Promise<unknown>;
type Answers = Record<string, (params: unknown, ask: Call) => Promise<unknown>>;

/** The section over a mock daemon that remembers what it was asked, with `answers` for its own. */
async function setup(answers: Answers = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const ask = connection.client.call.bind(connection.client) as Call;
  const calls: { method: string; params: unknown }[] = [];
  const answer: Call = (method, params) => {
    calls.push({ method, params });
    return answers[method]?.(params, ask) ?? ask(method, params);
  };
  vi.spyOn(connection.client, 'call').mockImplementation(
    answer as unknown as typeof connection.client.call,
  );
  const view = renderWithProviders(<NotificationsSettings />, { connection });
  const main = await screen.findByRole('switch', { name: '通知小窗' });
  return {
    ...view,
    main,
    notices: async () => (await connection.client.call('prefs.get', null)).notices,
    sent: (method: string) =>
      calls.filter((call) => call.method === method).map(({ params }) => params),
  };
}

beforeEach(() => toastQueue.clear());

describe('NotificationsSettings', () => {
  it('folds everything but its switch away while the window is off', async () => {
    const { user, main, notices, sent, unmount } = await setup();
    expect(main).toBeChecked();
    expect(main).toHaveAccessibleDescription('出現在螢幕右下角，可以直接回答');
    expect(screen.getAllByRole('switch')).toHaveLength(8);

    await user.click(main);
    expect(main).not.toBeChecked();
    await waitFor(() => expect(screen.getAllByRole('switch')).toHaveLength(1));
    expect(screen.queryByRole('group', { name: '勿擾' })).toBeNull();
    await waitFor(async () => expect((await notices()).isOn).toBe(false));
    expect(sent('prefs.update')).toEqual([{ notices: { isOn: false } }]);

    await user.click(main);
    expect(await screen.findByRole('switch', { name: '需要你' })).toBeChecked();
    expect(screen.getByRole('group', { name: '勿擾' })).toBeInTheDocument();
    unmount();
  });

  it.each([
    ['需要你', 'needsYou', '等你回答、允許或看計畫'],
    ['做完了', 'finished', '對話回覆了、目標做完了、沙箱搬好了'],
    ['出錯了', 'failed', '對話失敗、要重新登入、成員不能工作、沙箱沒搬成'],
    ['額度和電腦', 'computer', '額度用完和恢復、檔案開太多'],
    ['插件', 'plugins', '插件發來的通知'],
    ['在通知裡顯示內容', 'showsContent', '關閉後只寫是哪個帳號，也不能在卡片上回答'],
    ['提示音', 'sound', ''],
  ] as const)('turns 「%s」 over and sends nothing else', async (name, field, note) => {
    const { user, notices, sent, unmount } = await setup();
    const before = await notices();
    // Only the sound starts off.
    const isOn = field === 'sound';
    const toggle = screen.getByRole('switch', { name });
    expect(toggle).toHaveProperty('checked', !isOn);
    expect(toggle).toHaveAccessibleDescription(note);

    await user.click(toggle);
    expect(toggle).toHaveProperty('checked', isOn);
    await waitFor(async () => expect(await notices()).toEqual({ ...before, [field]: isOn }));
    expect(sent('prefs.update')).toEqual([{ notices: { [field]: isOn } }]);
    unmount();
  });

  it('keeps a switch turned before the last one is saved', async () => {
    let save = () => {};
    const saving = new Promise<void>((resolve) => {
      save = resolve;
    });
    const { user, notices, sent, queryClient, unmount } = await setup({
      'prefs.update': (params, ask) => saving.then(() => ask('prefs.update', params)),
    });
    const finished = screen.getByRole('switch', { name: '做完了' });
    const sound = screen.getByRole('switch', { name: '提示音' });
    await user.click(finished);
    await user.click(sound);
    expect(finished).not.toBeChecked();
    expect(sound).toBeChecked();

    await act(async () => save());
    await waitFor(() => expect(queryClient.isMutating()).toBe(0));
    expect(sent('prefs.update')).toEqual([
      { notices: { finished: false } },
      { notices: { sound: true } },
    ]);
    expect(await notices()).toMatchObject({ finished: false, sound: true });
    expect(finished).not.toBeChecked();
    expect(sound).toBeChecked();
    unmount();
  });

  it('turns a switch back when that is not saved, and says so', async () => {
    const { user, unmount } = await setup({
      'prefs.update': () => Promise.reject(new DaemonError(apiError('internal', 'refused'))),
    });
    const plugins = screen.getByRole('switch', { name: '插件' });
    await user.click(plugins);
    await waitFor(() => expect(toastQueue.visibleToasts).toHaveLength(1));
    await waitFor(() => expect(plugins).toBeChecked());
    unmount();
  });

  it('says nothing of a Dock, which Windows has none of', async () => {
    pretendPlatform('windows');
    const { unmount } = await setup();
    expect(screen.getByRole('group', { name: '勿擾' })).toBeInTheDocument();
    expect(document.body.textContent).not.toContain('Dock');
    unmount();
  });
});

describe('quiet time', () => {
  const EVENING = new Date(2026, 11, 22, 18, 30);
  const ENDS = {
    hour: new Date(2026, 11, 22, 19, 30),
    morning: new Date(2026, 11, 23, 8),
  };

  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(EVENING);
    pretendPlatform('mac');
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  const setupQuiet = () =>
    setup({
      // As the background service answers: the preferences, quiet until then.
      'deskNotice.setQuiet': async (params, ask) => {
        const { until } = params as SetDeskQuiet;
        const preferences = (await ask('prefs.get', null)) as Preferences;
        const quietUntil = until ? ENDS[until].toISOString() : null;
        return { ...preferences, notices: { ...preferences.notices, quietUntil } };
      },
    });

  it('lasts an hour, says until when, and ends at a press', async () => {
    const { user, sent, unmount } = await setupQuiet();
    expect(screen.getByRole('group', { name: '勿擾' })).toHaveAccessibleDescription(
      '不彈出卡片，需要你的事還在 App 裡',
    );
    await user.click(screen.getByRole('button', { name: '1 小時' }));

    const end = await screen.findByRole('button', { name: '結束勿擾' });
    expect(end).toHaveFocus();
    expect(end).toHaveAccessibleDescription('到下午7:30');
    expect(screen.queryByRole('button', { name: '1 小時' })).toBeNull();
    expect(sent('deskNotice.setQuiet')).toEqual([{ until: 'hour' }]);

    await user.click(end);
    expect(await screen.findByRole('button', { name: '1 小時' })).toHaveFocus();
    expect(screen.queryByText('到下午7:30')).toBeNull();
    expect(sent('deskNotice.setQuiet')).toEqual([{ until: 'hour' }, {}]);
    unmount();
  });

  it('lasts until tomorrow morning, or this one after midnight', async () => {
    const { user, sent, unmount } = await setupQuiet();
    await user.click(screen.getByRole('button', { name: '到明天早上 8 點' }));
    const end = await screen.findByRole('button', { name: '結束勿擾' });
    expect(end).toHaveAccessibleDescription('到 12月23日上午8:00');
    expect(sent('deskNotice.setQuiet')).toEqual([{ until: 'morning' }]);
    await user.click(end);
    await screen.findByRole('button', { name: '到明天早上 8 點' });

    vi.setSystemTime(new Date(2026, 11, 23, 2));
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
    expect(screen.getByRole('button', { name: '到早上 8 點' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '到明天早上 8 點' })).toBeNull();
    unmount();
  });

  it('goes back by itself once it is over, with the keyboard still in the row', async () => {
    const { user, unmount } = await setupQuiet();
    await user.click(screen.getByRole('button', { name: '1 小時' }));
    const end = await screen.findByRole('button', { name: '結束勿擾' });
    // The window went behind another, which leaves its focused element as it was.
    fireEvent.blur(end);
    await act(() => vi.advanceTimersByTimeAsync(59 * MINUTE));
    expect(end).toBeInTheDocument();
    await act(() => vi.advanceTimersByTimeAsync(MINUTE));
    expect(end).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '1 小時' })).toHaveFocus();
    unmount();
  });

  it('leaves the keyboard alone when that is elsewhere', async () => {
    const { user, main, unmount } = await setupQuiet();
    await user.click(screen.getByRole('button', { name: '1 小時' }));
    await screen.findByRole('button', { name: '結束勿擾' });
    act(() => main.focus());
    await act(() => vi.advanceTimersByTimeAsync(60 * MINUTE));
    expect(screen.getByRole('button', { name: '1 小時' })).toBeInTheDocument();
    expect(main).toHaveFocus();
    unmount();
  });
});

describe('in the list of settings', () => {
  const page = { route: '/settings/$section', path: '/settings/general' };

  it('has its place on this computer, not in a window linked to another one', async () => {
    const own = renderWithProviders(<SettingsPage />, page);
    await own.user.click(await screen.findByRole('link', { name: '通知' }));
    expect(await screen.findByRole('heading', { level: 2, name: '通知' })).toBeInTheDocument();
    expect(await screen.findByRole('switch', { name: '通知小窗' })).toBeInTheDocument();
    own.unmount();

    const linked = renderWithProviders(
      <LinkedWindowProvider value={mockLinkedWindow('Ada')}>
        <SettingsPage />
      </LinkedWindowProvider>,
      page,
    );
    expect(await screen.findByRole('link', { name: '外觀' })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: '通知' })).toBeNull();
    linked.unmount();
  });
});
