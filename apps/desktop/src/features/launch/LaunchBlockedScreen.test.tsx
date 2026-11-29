import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { I18nextProvider } from 'react-i18next';
import { describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import type { AppLocation, GateService } from '@/ipc/client';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import {
  MOCK_APPLICATIONS_APP,
  MOCK_DOWNLOADED_APP,
  MOCK_HOME_APPLICATIONS_APP,
} from '@/ipc/mock/appLocation';
import { LaunchBlockedScreen } from './LaunchBlockedScreen';

const DOWNLOADED: AppLocation = {
  path: MOCK_DOWNLOADED_APP,
  isTranslocated: true,
  isWritable: false,
  applications: MOCK_APPLICATIONS_APP,
  settle: 'move',
};
const MOVE = '移到「應用程式」並重新開啟';
const OPEN = '開啟「應用程式」裡的版本';
const REOPEN = '重新開啟';
const FINDER = '在 Finder 中顯示';
const CONFIRM_TITLE = '要把 Claude Manager 移到「應用程式」資料夾嗎？';
const UNREACHABLE = '另一份 Claude Manager 的背景服務沒有回應';

function show(location: AppLocation, service: GateService = { state: 'none' }) {
  const { host } = createMockConnection({ live: false, latency: 0 });
  const ask = vi.spyOn(host, 'launchBlockedService').mockResolvedValue(service);
  const move = vi.spyOn(host, 'moveToApplications').mockResolvedValue();
  const user = userEvent.setup();
  render(
    <I18nextProvider i18n={i18n}>
      <LaunchBlockedScreen host={host} location={location} />
    </I18nextProvider>,
  );
  return { host, user, ask, move };
}

function unreachableRejection() {
  return new DaemonError(
    apiError('app_move_failed', 'the background service does not answer', {
      reason: 'service_unreachable',
      path: MOCK_DOWNLOADED_APP,
    }),
  );
}

describe('a launch outside the Applications folder', () => {
  it('names where it was opened and where it goes, and moves it from there', async () => {
    const { user, ask, move } = show(DOWNLOADED);
    expect(
      screen.getByRole('heading', { name: '請先把 Claude Manager 移到「應用程式」' }),
    ).toBeInTheDocument();
    expect(screen.getByText('~/Downloads/Claude Manager.app')).toBeInTheDocument();
    expect(screen.getByText(MOCK_APPLICATIONS_APP)).toBeInTheDocument();
    expect(screen.getByText('移好之前，Claude Manager 不會啟動任何背景服務。')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: MOVE }));
    expect(ask).toHaveBeenCalledOnce();
    expect(move).toHaveBeenCalledOnce();
  });

  it('names the Applications folder in the home folder when the move goes there', () => {
    show({ ...DOWNLOADED, applications: MOCK_HOME_APPLICATIONS_APP });
    expect(screen.getByText('~/Applications/Claude Manager.app')).toBeInTheDocument();
  });

  it('shows the window without waiting for a background service', async () => {
    const { host } = show(DOWNLOADED);
    const ready = vi.spyOn(host, 'ready');
    await waitFor(() => expect(ready).toHaveBeenCalled());
  });

  it('waits while it asks about a background service', async () => {
    const { host, user, move } = show(DOWNLOADED);
    let answer: (service: GateService) => void = () => {};
    vi.spyOn(host, 'launchBlockedService').mockImplementation(
      () => new Promise((resolve) => (answer = resolve)),
    );
    const button = screen.getByRole('button', { name: MOVE });
    await user.click(button);
    expect(button).toHaveAttribute('data-pending', 'true');
    expect(screen.getByRole('status')).toHaveTextContent('正在檢查是否有背景服務在執行');
    expect(screen.getByRole('button', { name: '結束' })).toBeEnabled();
    answer({ state: 'none' });
    await waitFor(() => expect(move).toHaveBeenCalledOnce());
  });

  it('says why moving failed and leaves dragging it in Finder', async () => {
    const { host, user, move } = show(DOWNLOADED);
    move.mockRejectedValue(
      new DaemonError(
        apiError('app_move_failed', 'moving failed', {
          detail: 'Permission denied (os error 13)',
          path: MOCK_DOWNLOADED_APP,
        }),
      ),
    );
    const reveal = vi.spyOn(host, 'revealInFinder').mockResolvedValue();
    await user.click(screen.getByRole('button', { name: MOVE }));
    expect(await screen.findByRole('alert')).toHaveTextContent(
      '無法把 Claude Manager 移到「應用程式」資料夾',
    );
    expect(screen.queryByRole('button', { name: MOVE })).toBeNull();
    await user.click(screen.getByRole('button', { name: FINDER }));
    expect(reveal).toHaveBeenCalledWith(MOCK_DOWNLOADED_APP);
  });

  it('quits without stopping anything, from the button or ⌘Q', async () => {
    const { host, user } = show(DOWNLOADED);
    const quit = vi.spyOn(host, 'quit').mockResolvedValue();
    await user.click(screen.getByRole('button', { name: '結束' }));
    expect(quit).toHaveBeenCalledWith({ stopAll: false });
  });
});

describe('what the shell decided', () => {
  it.each([
    ['move', MOVE],
    ['reopen', REOPEN],
    ['open', OPEN],
  ] as const)('offers %s with its own button, after Finder', (settle, name) => {
    show({ ...DOWNLOADED, settle });
    const action = screen.getByRole('button', { name });
    const finder = screen.getByRole('button', { name: FINDER });
    expect(action).toHaveAttribute('data-variant', 'primary');
    expect(finder).toHaveAttribute('data-variant', 'secondary');
    expect(finder.compareDocumentPosition(action) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('reopens a copy already in Applications without asking about a service', async () => {
    const { user, ask, move } = show({
      ...DOWNLOADED,
      path: MOCK_APPLICATIONS_APP,
      applications: null,
      settle: 'reopen',
    });
    expect(screen.getByText(/它已經在「應用程式」裡/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: REOPEN }));
    expect(move).toHaveBeenCalledOnce();
    expect(ask).not.toHaveBeenCalled();
  });

  it('opens the same or newer copy in Applications at once, leaving this one', async () => {
    const { user, ask, move } = show({ ...DOWNLOADED, settle: 'open' });
    expect(
      screen.getByRole('heading', { name: '請從「應用程式」開啟 Claude Manager' }),
    ).toBeInTheDocument();
    expect(screen.getByText(/已經有相同或更新版本的 Claude Manager/)).toBeInTheDocument();
    expect(screen.getByText('改為開啟')).toBeInTheDocument();
    expect(screen.getByText(MOCK_APPLICATIONS_APP)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: OPEN }));
    expect(move).toHaveBeenCalledOnce();
    expect(ask).not.toHaveBeenCalled();
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });

  it('only offers Finder when the app can’t get there itself', () => {
    show({ ...DOWNLOADED, isTranslocated: false, applications: null, settle: 'manual' });
    for (const name of [MOVE, OPEN, REOPEN]) {
      expect(screen.queryByRole('button', { name })).toBeNull();
    }
    expect(screen.getByRole('button', { name: FINDER })).toHaveAttribute('data-variant', 'primary');
    expect(screen.getByText(/這個視窗隨後會自動關閉/)).toBeInTheDocument();
  });
});

describe('a background service that runs accounts', () => {
  it('moves at once when it runs none', async () => {
    const { user, move } = show(DOWNLOADED, { state: 'running', accounts: 0 });
    await user.click(screen.getByRole('button', { name: MOVE }));
    expect(move).toHaveBeenCalledOnce();
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });

  it('asks first, naming how many accounts stop, and moves once agreed', async () => {
    const { user, move } = show(DOWNLOADED, { state: 'running', accounts: 2 });
    await user.click(screen.getByRole('button', { name: MOVE }));
    const dialog = await screen.findByRole('alertdialog', { name: CONFIRM_TITLE });
    expect(dialog).toHaveTextContent('會先結束，移到「應用程式」資料夾，再從那裡重新開啟');
    expect(dialog).toHaveTextContent('2 個執行中的帳號會停止');
    expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus();
    expect(move).not.toHaveBeenCalled();

    await user.click(within(dialog).getByRole('button', { name: '移動並重新開啟' }));
    expect(move).toHaveBeenCalledOnce();
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
  });

  it('leaves everything as it was when the person cancels', async () => {
    const { user, move } = show(DOWNLOADED, { state: 'running', accounts: 2 });
    await user.click(screen.getByRole('button', { name: MOVE }));
    const dialog = await screen.findByRole('alertdialog', { name: CONFIRM_TITLE });
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(move).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: MOVE })).toBeEnabled();
    expect(screen.queryByRole('status')).toBeNull();
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('says a service of another version stops with its accounts', async () => {
    const { user } = show(DOWNLOADED, { state: 'running', accounts: null });
    await user.click(screen.getByRole('button', { name: MOVE }));
    const dialog = await screen.findByRole('alertdialog', { name: CONFIRM_TITLE });
    expect(dialog).toHaveTextContent('另一個版本的 Claude Manager 背景服務正在執行');
    expect(dialog).not.toHaveTextContent('個執行中的帳號會停止');
  });
});

describe('a background service that doesn’t answer', () => {
  it('moves nothing, says what to do, and checks again on the next press', async () => {
    const { user, ask, move } = show(DOWNLOADED, { state: 'unreachable' });
    await user.click(screen.getByRole('button', { name: MOVE }));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(UNREACHABLE);
    expect(alert).toHaveTextContent('在那裡重新啟動背景服務，或重新啟動 Mac');
    expect(move).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: FINDER })).toBeEnabled();
    expect(screen.getByRole('button', { name: '結束' })).toBeEnabled();

    ask.mockResolvedValue({ state: 'none' });
    await user.click(screen.getByRole('button', { name: MOVE }));
    expect(ask).toHaveBeenCalledTimes(2);
    expect(move).toHaveBeenCalledOnce();
  });

  it('says the same when the shell refuses to move for it', async () => {
    const { user, move } = show(DOWNLOADED);
    move.mockRejectedValue(unreachableRejection());
    await user.click(screen.getByRole('button', { name: MOVE }));
    expect(await screen.findByRole('alert')).toHaveTextContent(UNREACHABLE);
    expect(screen.queryByText('無法把 Claude Manager 移到「應用程式」資料夾')).toBeNull();
    expect(screen.getByRole('button', { name: MOVE })).toBeEnabled();
  });
});
