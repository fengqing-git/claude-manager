import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { queryKeys } from '@/ipc/queryKeys';
import type { DiskMoveStage } from '@/ipc/types';
import { idleAccount, movingAccount, sampleDiskLocations, stubDisks } from '@/test/disks';
import { renderWithProviders } from '@/test/renderWithProviders';
import { RestartDaemonButton } from './RestartDaemonButton';

/** The button while the only account's sandbox moves and has come as far as `stage`. */
async function renderWhile(stage: DiskMoveStage) {
  const moving = movingAccount(idleAccount('work'), stage);
  const { connection } = stubDisks({
    locations: sampleDiskLocations([moving]),
    accounts: [moving],
  });
  const view = renderWithProviders(
    <RestartDaemonButton label={(willAsk) => (willAsk ? 'restart…' : 'restart')} />,
    { connection },
  );
  await waitFor(() => expect(view.queryClient.getQueryData(queryKeys.instances)).toBeDefined());
  return view;
}

describe('restarting the background service while a sandbox moves', () => {
  it('asks first, and says that the move is called off', async () => {
    const { user, unmount } = await renderWhile('copying');
    await user.click(await screen.findByRole('button', { name: 'restart…' }));
    const dialog = await screen.findByRole('alertdialog', { name: '重新啟動背景服務？' });
    expect(dialog).toHaveTextContent('正在進行的沙箱搬移會取消，帳號留在原位置，之後可以再搬。');
    expect(dialog).not.toHaveTextContent('執行中的帳號');
    unmount();
  });

  it('has nothing to ask once the account has changed places', async () => {
    const { unmount } = await renderWhile('removingOld');
    expect(screen.getByRole('button', { name: 'restart' })).toBeVisible();
    unmount();
  });
});
