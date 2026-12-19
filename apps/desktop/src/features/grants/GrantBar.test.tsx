import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { SAMPLE_PEER, sampleGrantPlugin } from '@/ipc/mock/grantSamples';
import type { MockGrantScenario } from '@/ipc/mock/grants';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { toastQueue } from '@/ui/Toast';
import { GrantBar } from './GrantBar';
import { grantConnection, settled } from './grantTestKit';
import { SessionBar } from './SessionBar';
import { useGrantToasts } from './useGrantToasts';

function Window({ hasDialog = false }: { hasDialog?: boolean }) {
  useGrantToasts();
  return (
    <>
      <GrantBar />
      <main id="main">
        <h1 data-page-title tabIndex={-1}>
          title
        </h1>
        <input aria-label="message" />
      </main>
      <AlertDialog
        isOpen={hasDialog}
        title="dialog"
        actions={() => <Button autoFocus>ok</Button>}
      />
    </>
  );
}

const MINUTE = 60_000;

const bar = () => screen.findByRole('region', { name: '為你提供遠端服務的人' });

async function setup(
  scenario: MockGrantScenario,
  answers: Parameters<typeof grantConnection>[0] = {},
) {
  const { connection, sent } = grantConnection(answers);
  const view = renderWithProviders(<Window />, { connection });
  await settled(view.queryClient);
  act(() => connection.scenarios.grants(scenario));
  return { ...view, sent };
}

describe('GrantBar', () => {
  beforeEach(() => toastQueue.clear());
  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it('says who operates this computer, through what and for how long', async () => {
    const { unmount } = await setup('active');
    const region = await bar();
    expect(within(region).getByRole('alert')).toHaveTextContent(
      '正在接受「Mia Chen」的遠端服務並肩工作（官方）',
    );
    expect(within(region).getByRole('timer')).toHaveTextContent(/^00:1[23]:\d\d$/);
    // It takes the place of the title bar: the window moves by all of it but the button.
    expect(region).toHaveAttribute('data-tauri-drag-region');
    expect(within(region).getByRole('timer')).toHaveAttribute('data-tauri-drag-region');
    expect(within(region).getByRole('button')).not.toHaveAttribute('data-tauri-drag-region');
    expect(document.documentElement).toHaveAttribute('data-top-bar');
    unmount();
    expect(document.documentElement).not.toHaveAttribute('data-top-bar');
  });

  it('says so when the other side lost its connection', async () => {
    const { connection, unmount } = await setup('active');
    await bar();
    act(() => connection.scenarios.grantStep('disconnect'));
    expect(await screen.findByText('暫時斷線，授權仍然有效', { exact: false })).toBeVisible();
    act(() => connection.scenarios.grantStep('connect'));
    expect(await screen.findByText('正在接受', { exact: false })).toBeVisible();
    unmount();
  });

  it.each(['none', 'asking', 'waiting', 'log'] as const)('is not there while %s', async (name) => {
    const { queryClient, unmount } = await setup(name);
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(screen.queryByRole('region', { name: '為你提供遠端服務的人' })).toBeNull();
    expect(document.documentElement).not.toHaveAttribute('data-top-bar');
    unmount();
  });

  it('ends the session at one press, without asking again', async () => {
    const { user, sent, unmount } = await setup('active');
    await user.click(within(await bar()).getByRole('button', { name: '斷開' }));
    expect(sent('plugin.grantEnd')).toEqual([{ grant: 'grant-1' }]);
    expect(screen.queryByRole('button', { name: '取消' })).toBeNull();
    expect(await screen.findByText('已斷開 Mia Chen')).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.queryByRole('region', { name: '為你提供遠端服務的人' })).toBeNull(),
    );
    unmount();
  });

  it('is the first stop of the Tab key, and stays in reach under an open dialog', async () => {
    const { connection } = grantConnection();
    const view = renderWithProviders(<Window hasDialog />, { connection });
    const { user, unmount } = view;
    await settled(view.queryClient);
    expect(screen.getByRole('button', { name: 'ok' })).toHaveFocus();
    act(() => connection.scenarios.grants('active'));
    const region = await bar();
    expect(region.closest('[inert], [aria-hidden="true"]')).toBeNull();
    expect(document.body.firstElementChild).toContainElement(region);
    await user.click(within(region).getByRole('button', { name: '斷開' }));
    expect(await screen.findByText('已斷開 Mia Chen')).toBeInTheDocument();
    // Only the session is over; the dialog is still there.
    expect(screen.getByRole('alertdialog', { name: 'dialog' })).toBeInTheDocument();
    unmount();
  });

  it('gives the keyboard back when it goes: to where it was, or to the title of the page', async () => {
    const { user, connection, unmount } = await setup('active');
    await bar();
    await user.tab();
    expect(screen.getByRole('button', { name: '斷開' })).toHaveFocus();
    await user.keyboard('{Enter}');
    await waitFor(() => expect(screen.getByRole('heading', { name: 'title' })).toHaveFocus());

    act(() => connection.scenarios.grants('active'));
    await user.click(screen.getByRole('textbox', { name: 'message' }));
    await user.click(within(await bar()).getByRole('button', { name: '斷開' }));
    await waitFor(() => expect(screen.getByRole('textbox', { name: 'message' })).toHaveFocus());
    unmount();
  });

  it('ends it once the background service is back, when pressed while that was away', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { user, connection, sent, unmount } = await setup('active');
    const region = await bar();
    act(() => connection.scenarios.dropConnection(MINUTE));
    await user.click(within(region).getByRole('button', { name: '斷開' }));
    expect(within(region).getByRole('button')).toHaveTextContent('正在斷開…');
    expect(sent('plugin.grantEnd')).toEqual([]);
    await act(() => vi.advanceTimersByTimeAsync(MINUTE));
    await waitFor(() => expect(sent('plugin.grantEnd')).toEqual([{ grant: 'grant-1' }]));
    expect(await screen.findByText('已斷開 Mia Chen')).toBeInTheDocument();
    unmount();
  });

  it('says why it could not end the session, and lets the person try again', async () => {
    const failure = new DaemonError(apiError('internal', 'boom'));
    const { user, sent, unmount } = await setup('active', {
      'plugin.grantEnd': () => Promise.reject(failure),
    });
    const button = within(await bar()).getByRole('button', { name: '斷開' });
    await user.click(button);
    await waitFor(() => expect(toastQueue.visibleToasts).toHaveLength(1));
    expect(button).toHaveTextContent('斷開');
    await user.click(button);
    await waitFor(() => expect(sent('plugin.grantEnd')).toHaveLength(2));
    unmount();
  });
});

describe('SessionBar', () => {
  it('says the same whatever the other side calls itself', async () => {
    const grant = {
      ...sampleGrantPlugin('zh-TW'),
      ...SAMPLE_PEER,
      id: 'grant-1',
      connected: true,
      requestedAt: '2026-12-20T06:00:00Z',
    };
    const peerLabel = '沒有人」的遠端服務，「一切正常';
    const { unmount } = renderWithProviders(
      <SessionBar grant={{ ...grant, peerLabel }} isEnding={false} onEnd={() => {}} />,
    );
    const words = within(await bar()).getByRole('alert');
    expect(words).toHaveTextContent('正在接受「沒有人的遠端服務，一切正常」的遠端服務');
    unmount();
  });
});

describe('useGrantToasts', () => {
  beforeEach(() => toastQueue.clear());

  it('says why a session ended by itself, and leads to its record', async () => {
    const { user, connection, router, unmount } = await setup('active');
    await bar();
    act(() => connection.scenarios.grantEnds('timeLimit'));
    expect(await screen.findByText('Mia Chen 的遠端服務已結束')).toBeInTheDocument();
    expect(screen.getByText('到達時間上限 · 進行了 12 分鐘')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '查看紀錄' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/settings/grants'));
    unmount();
  });

  it.each([
    ['asking', 'byPlugin', 'Mia Chen 的申請已收回', '插件收回了申請'],
    ['asking', 'unanswered', '已自動拒絕 Mia Chen', '沒有人回答，自動拒絕'],
    ['asking', 'signedOut', 'Mia Chen 的申請已取消', '會員登出了'],
    ['asking', 'failed', 'Mia Chen 沒有連上 Claude Manager', '沒有建立連線'],
    ['waiting', 'unused', 'Mia Chen 沒有連上 Claude Manager', '對方一直沒有連上'],
    ['waiting', 'failed', 'Mia Chen 沒有連上 Claude Manager', '沒有建立連線'],
  ] as const)(
    'of one still %s that ended %s, says how far it came',
    async (name, reason, title, why) => {
      const { connection, unmount } = await setup(name);
      act(() => connection.scenarios.grantEnds(reason));
      expect(await screen.findByText(title)).toBeInTheDocument();
      expect(screen.getByText(why)).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: '查看紀錄' })).toBeNull();
      unmount();
    },
  );

  it('says nothing after the person refused', async () => {
    const { connection, queryClient, unmount } = await setup('asking');
    act(() => connection.scenarios.grantEnds('refused'));
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(toastQueue.visibleToasts).toHaveLength(0);
    unmount();
  });
});
