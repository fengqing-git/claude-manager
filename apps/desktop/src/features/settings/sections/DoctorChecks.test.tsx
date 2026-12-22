import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import {
  answerDisks,
  missingFor,
  placesWith,
  T7,
} from '@/features/accounts/disk/missingDiskTestKit';
import { createMockConnection } from '@/ipc/mock';
import type { Check } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { DoctorChecks } from './DoctorChecks';

describe('the check of every place sandboxes are in', () => {
  it('has a line for each, and looks again where one is missing', async () => {
    const check = (outcome: 'missing' | 'low', path: string): Check => ({
      id: 'disk_location',
      status: 'warning',
      outcome,
      params: { path, free: '12' },
      fix: null,
    });
    const connection = createMockConnection({ live: false, latency: 0 });
    const asked = answerDisks(connection, () => placesWith(missingFor()));
    const call = connection.client.call.bind(connection.client);
    connection.client.call = (async (method: string, params: unknown) =>
      method === 'system.doctor'
        ? [check('missing', T7), check('low', '/Volumes/Backup/Claude Manager Linux')]
        : call(method as never, params as never)) as typeof connection.client.call;
    const warned = vi.spyOn(console, 'error');
    const { user, unmount } = renderWithProviders(<DoctorChecks />, { connection });
    await user.click(await screen.findByRole('button', { name: '執行檢查' }));
    expect(await screen.findByText(/T7/)).toBeVisible();
    expect(screen.getByText(/Backup/)).toBeVisible();
    // One button only: a full disk is not something to look at again.
    await user.click(screen.getByRole('button', { name: '重新檢查' }));
    await waitFor(() => expect(asked).toHaveBeenCalledWith('diskLocation.recheck', null));
    expect(warned).not.toHaveBeenCalledWith(expect.stringContaining('same key'), expect.anything());
    unmount();
  });
});
