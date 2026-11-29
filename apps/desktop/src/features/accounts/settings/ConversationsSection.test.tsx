import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { useInstanceById } from '@/ipc/queries';
import { ids, pretendPlatform, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ConversationsSection } from './ConversationsSection';

function renderWork(connection: MockConnection) {
  function Content() {
    const current = useInstanceById(ids.work);
    return current ? <ConversationsSection view={current} /> : null;
  }
  return renderWithProviders(<Content />, { connection });
}

describe('an account’s conversation sync', () => {
  it('turns off for this account alone, leaving the others and the switch for everyone', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    const others = (await connection.client.call('instance.list', null)).slice(1);
    const before = await connection.client.call('prefs.get', null);
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWork(connection);

    const control = await screen.findByRole('switch', { name: '同步對話' });
    expect(control).toBeChecked();
    expect(screen.getByText('共用資料夾裡的對話，和其他帳號及這台 Mac 互通')).toBeVisible();
    expect(screen.getByText('關閉後，這個帳號只用自己沙箱裡的對話。')).toBeVisible();
    // The retired pool between accounts has no switch any more.
    expect(screen.getAllByRole('switch')).toHaveLength(1);

    control.focus();
    await user.keyboard(' ');
    await waitFor(() => expect(control).not.toBeChecked());
    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.work,
      patch: { syncHostSessions: false },
    });
    expect(await connection.client.call('prefs.get', null)).toEqual(before);
    expect((await connection.client.call('instance.list', null)).slice(1)).toEqual(others);
    unmount();
  });

  it('moves the switch at once while the daemon is still busy', async () => {
    const connection = createMockConnection({ live: false, latency: 500 });
    const { user, unmount } = renderWork(connection);
    const control = await screen.findByRole('switch', { name: '同步對話' }, { timeout: 3000 });
    await waitFor(() => expect(control).toBeEnabled(), { timeout: 3000 });
    expect(control).toBeChecked();
    control.focus();
    await user.keyboard(' ');
    expect(control).not.toBeChecked();
    const settled = async () =>
      (await connection.client.call('instance.get', { instance: ids.work })).instance
        .syncHostSessions;
    await waitFor(async () => expect(await settled()).toBe(false), { timeout: 3000 });
    expect(control).not.toBeChecked();
    unmount();
  });

  it('waits for the switch for everyone, and says where that one is', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await connection.client.call('prefs.update', { conversationSync: false });
    const { unmount } = renderWork(connection);
    expect(await screen.findByText('已在「設定 › 對話」關閉所有帳號的同步')).toBeVisible();
    const control = screen.getByRole('switch', { name: '同步對話' });
    expect(control).toBeDisabled();
    // Its own choice stays, for when sync is on again.
    expect(control).toBeChecked();
    unmount();
  });

  it('speaks of this PC on Windows, as Settings › 對話 does', async () => {
    pretendPlatform('windows');
    const { unmount } = renderWithProviders(<ConversationsSection view={sampleInstance('work')} />);
    expect(
      await screen.findByText('共用資料夾裡的對話，和其他帳號及這台電腦互通'),
    ).toBeInTheDocument();
    expect(document.body.textContent).not.toContain('Mac');
    unmount();
  });
});
