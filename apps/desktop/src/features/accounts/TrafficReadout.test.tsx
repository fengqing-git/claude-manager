import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { applyEvent } from '@/ipc/events';
import type { TrafficSample } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { OverviewPage } from './OverviewPage';

async function rowOf(name: RegExp): Promise<HTMLElement> {
  const list = await screen.findByRole('list', { name: '帳號' });
  const row = (await within(list).findByRole('link', { name })).closest('li');
  if (!row) throw new Error('no row');
  return row;
}

describe('the overview’s traffic readout', () => {
  it('shows a running account’s live rates with the totals, and nothing once it stops', async () => {
    const view = renderWithProviders(<OverviewPage />);
    const work = await rowOf(/^Work，claude1/);
    const research = await rowOf(/^Research，claude4/);
    // The cache tells its observers a moment later, as it does for the daemon's events.
    const send = (sample: TrafficSample) =>
      act(async () => {
        applyEvent(view.queryClient, { event: 'instance.traffic', data: sample });
        await new Promise((resolve) => setTimeout(resolve, 0));
      });

    // Nothing before the first sample.
    expect(within(work).queryByText('上傳')).toBeNull();
    await send({
      instance: ids.work,
      up: 2_140,
      down: 48_300,
      sent: 12_300_000,
      received: 340_000_000,
    });
    const readout = within(work).getByTitle('已上傳 12.3 MB · 已下載 340 MB');
    expect(readout).toHaveTextContent('上傳 2.1KB/s');
    expect(readout).toHaveTextContent('下載 48KB/s');
    expect(readout).not.toHaveAttribute('data-idle');

    // A stopped account has no readout, even if a sample strays in.
    await send({ instance: ids.research, up: 9_000, down: 9_000, sent: 1, received: 1 });
    expect(within(research).queryByText('上傳')).toBeNull();

    // Quiet for a few seconds: settled at zero.
    for (let second = 0; second < 3; second += 1) {
      await send({
        instance: ids.work,
        up: 120,
        down: 640,
        sent: 12_300_120,
        received: 340_000_640,
      });
    }
    expect(readout).toHaveAttribute('data-idle');
    expect(readout).toHaveTextContent('上傳 0KB/s');

    await view.user.click(within(work).getByRole('button', { name: '停止' }));
    await waitFor(() => expect(within(work).queryByText('上傳')).toBeNull());
    view.unmount();
  });
});
