import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { DaemonClient } from '@/ipc/client';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import { useInstanceById } from '@/ipc/queries';
import { renderWithProviders } from '@/test/renderWithProviders';
import { HardwareSection } from './HardwareSection';

describe('hardware edits', () => {
  it('shows the model, serial numbers and UUIDs without a way to change them', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const [view] = await connection.client.call('instance.list', null);
    if (!view) throw new Error('missing account');
    const { presetLabel, board, system, chassis, disks, gpu } = view.instance.hardware;
    const { unmount } = renderWithProviders(<HardwareSection view={view} />, { connection });

    expect(await screen.findByText(presetLabel)).toBeVisible();
    for (const value of [
      board.serial,
      system.serial,
      system.uuid,
      chassis.serial,
      disks[0]?.serial ?? '',
      gpu.serial,
      gpu.uuid,
    ]) {
      expect(screen.getByText(value)).toBeVisible();
      expect(screen.queryByDisplayValue(value)).not.toBeInTheDocument();
    }
    // The CPU brand, asset tag, BIOS version and date, SKU and WWN stay editable.
    expect(screen.getAllByRole('textbox')).toHaveLength(6);
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
    unmount();
  });

  it('puts a refused value back and says so next to the field', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const [view] = await connection.client.call('instance.list', null);
    if (!view) throw new Error('missing account');
    const brand = view.instance.hardware.cpu.brand;
    const call = connection.client.call.bind(connection.client);
    vi.spyOn(connection.client, 'call').mockImplementation(((method: MethodName, params: never) =>
      method === 'instance.update'
        ? Promise.reject(
            new DaemonError(apiError('invalid_request', 'cpu.brand must not contain commas')),
          )
        : call(method, params)) as DaemonClient['call']);
    function Content() {
      const current = useInstanceById(view?.instance.id);
      return current ? <HardwareSection view={current} /> : null;
    }
    const { user, unmount } = renderWithProviders(<Content />, { connection });

    const field = await screen.findByRole('textbox', { name: '型號' });
    await user.clear(field);
    await user.type(field, 'Example CPU, 3.2GHz{Enter}');

    await waitFor(() => expect(field).toHaveValue(brand));
    expect(screen.getByText('沒有儲存，已還原原本的值。')).toBeVisible();
    await user.type(field, ' ');
    expect(screen.queryByText('沒有儲存，已還原原本的值。')).not.toBeInTheDocument();
    unmount();
  });
});
