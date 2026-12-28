import { screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { EDIT_PROXY, notStored, toWhatIsMissing } from '@/features/errors/proxyFixTestKit';
import { apiError } from '@/ipc/errors';
import { ids } from '@/ipc/mock/fixtures';
import { useInstances } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useChromeFailures } from './useChromeFailures';

function Listener() {
  useInstances();
  useChromeFailures();
  return null;
}

afterEach(() => toastQueue.clear());

describe('an account’s Chrome that cannot open', () => {
  it('is said once, and Claude Desktop’s own failures are left to its line', async () => {
    const { connection, queryClient, unmount } = renderWithProviders(<Listener />);
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.instances)).toBeDefined());
    const error = apiError('internal', 'apt-get exited with status 100');
    connection.desktopApp.publishForeign({ instance: ids.work, phase: 'failed', error });
    connection.desktopApp.publishForeign({
      instance: ids.work,
      app: 'chrome',
      phase: 'failed',
      error,
    });
    expect(await screen.findByText('無法開啟 Work 的 Chrome')).toBeInTheDocument();
    expect(toastQueue.visibleToasts).toHaveLength(1);
    unmount();
  });

  it('leads to the account’s proxy where nothing is stored for it', async () => {
    const { connection, queryClient, user, unmount } = renderWithProviders(<Listener />);
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.instances)).toBeDefined());
    connection.desktopApp.publishForeign({
      instance: ids.research,
      app: 'chrome',
      phase: 'failed',
      error: notStored('Taipei'),
    });
    expect(await screen.findByText('無法開啟 Research 的 Chrome')).toBeInTheDocument();
    await toWhatIsMissing(user, screen.getByRole('button', { name: EDIT_PROXY }));
    unmount();
  });

  it('leaves one another Claude Manager shows to the question about taking it over', async () => {
    const { connection, queryClient, unmount } = renderWithProviders(<Listener />);
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.instances)).toBeDefined());
    const status = { instance: ids.work, app: 'chrome', phase: 'failed' } as const;
    connection.desktopApp.publishForeign({
      ...status,
      error: apiError('busy', 'already open for this account', { reason: 'open_elsewhere' }),
    });
    connection.desktopApp.publishForeign({
      ...status,
      error: apiError('internal', 'apt-get exited with status 100'),
    });
    expect(await screen.findByText('無法開啟 Work 的 Chrome')).toBeInTheDocument();
    expect(toastQueue.visibleToasts).toHaveLength(1);
    expect(screen.queryByText('Claude Manager 正在忙')).toBeNull();
    unmount();
  });

  it('says while it is being installed, and stops saying once it is not', async () => {
    const { connection, queryClient, unmount } = renderWithProviders(<Listener />);
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.instances)).toBeDefined());
    const status = { instance: ids.work, app: 'chrome' } as const;
    connection.desktopApp.publishForeign({ ...status, phase: 'installing', received: 1 });
    connection.desktopApp.publishForeign({ ...status, phase: 'installing', received: 2 });
    expect(await screen.findByText('正在為 Work 安裝 Chrome…')).toBeInTheDocument();
    expect(toastQueue.visibleToasts).toHaveLength(1);
    connection.desktopApp.publishForeign({ ...status, phase: 'running' });
    await waitFor(() => expect(toastQueue.visibleToasts).toHaveLength(0));
    unmount();
  });
});
