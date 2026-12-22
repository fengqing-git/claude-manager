import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { answerDisks, missingFor, placesWith } from '@/features/accounts/disk/missingDiskTestKit';
import { createMockConnection } from '@/ipc/mock';
import { RESET_CONFIRMATION } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { RemoveAllDataDialog } from './RemoveAllDataDialog';

describe('removing all data', () => {
  it('asks for the phrase in the person’s language but sends the daemon’s own', async () => {
    const { user, connection, router, unmount } = renderWithProviders(
      <RemoveAllDataDialog isOpen onOpenChange={vi.fn()} />,
    );
    const calls: unknown[] = [];
    const call = connection.client.call.bind(connection.client);
    connection.client.call = ((method: string, params: unknown) => {
      if (method === 'system.reset') calls.push(params);
      return call(method as never, params as never);
    }) as typeof connection.client.call;
    const confirm = await screen.findByRole('button', { name: '移除所有資料' });
    expect(confirm).toBeDisabled();
    await user.type(screen.getByRole('textbox', { name: /輸入/ }), '移除所有資料');
    await user.click(confirm);
    await waitFor(() => expect(calls).toEqual([{ confirm: RESET_CONFIRMATION }]), {
      timeout: 5000,
    });
    await waitFor(() => expect(router.state.location.pathname).toBe('/welcome'), {
      timeout: 5000,
    });
    expect(await connection.client.call('instance.list', null)).toEqual([]);
    unmount();
  });

  it('starts on Cancel, so a stray Return removes nothing', async () => {
    const { unmount } = renderWithProviders(<RemoveAllDataDialog isOpen onOpenChange={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole('button', { name: '取消' })).toHaveFocus());
    unmount();
  });

  it('says which disk is missing, whose sandboxes can only go once it is back', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    answerDisks(connection, () => placesWith(missingFor()));
    const { unmount } = renderWithProviders(<RemoveAllDataDialog isOpen onOpenChange={vi.fn()} />, {
      connection,
    });
    expect(
      await screen.findByText('磁碟「T7」沒接上，上面那一份會在下次接上時刪除。'),
    ).toBeVisible();
    unmount();
  });
});
