import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { useInstances } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useChromeOffers } from './useChromeOffers';

const WORK = '「Work」沙箱裡的程式想開啟網頁';
const PERSONAL = '「Personal」沙箱裡的程式想開啟網頁';

function Listener() {
  useInstances();
  useChromeOffers();
  return null;
}

async function renderListener() {
  const connection = createMockConnection({ live: false, latency: 0, guestBrowser: true });
  const view = renderWithProviders(<Listener />, { connection });
  await waitFor(() => expect(view.queryClient.getQueryData(queryKeys.instances)).toBeDefined());
  await waitFor(() => expect(view.queryClient.getQueryData(queryKeys.chromeOffers)).toEqual([]));
  return view;
}

async function findOffer(title: string) {
  const region = await screen.findByRole('region', { name: /通知|Notifications/ });
  const toast = (await within(region).findByText(title)).closest('[role="alertdialog"]');
  if (!(toast instanceof HTMLElement)) throw new Error('Missing offer');
  return within(toast);
}

/** Lets the mock's events and the effects they cause run. */
async function settle() {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
}

afterEach(() => toastQueue.clear());

describe('pages programs in an account’s Linux ask for while its Chrome is closed', () => {
  it('are offered once per account, and Chrome opens as the browser button opens it', async () => {
    const { connection, queryClient, user, unmount } = await renderListener();
    const call = vi.spyOn(connection.client, 'call');
    connection.scenarios.pageFromLinux(1);
    connection.scenarios.pageFromLinux(1);
    connection.scenarios.pageFromLinux(2);
    const offer = await findOffer(WORK);
    await findOffer(PERSONAL);
    expect(offer.getByText('開啟 Chrome 後就會看到。')).toBeVisible();
    expect(toastQueue.visibleToasts).toHaveLength(2);

    await user.click(offer.getByRole('button', { name: '開啟 Chrome' }));
    await waitFor(() =>
      expect(call.mock.calls.filter(([method]) => method === 'browser.open')).toEqual([
        ['browser.open', { instance: ids.work }],
      ]),
    );
    await waitFor(() => expect(screen.queryByText(WORK)).toBeNull());
    expect(queryClient.getQueryData(queryKeys.chromeOffers)).toEqual([ids.personal]);
    // Chrome is open now and shows what Linux asks for by itself.
    expect(await connection.desktopApp.statuses()).toContainEqual({
      instance: ids.work,
      app: 'chrome',
      phase: 'running',
    });
    connection.scenarios.pageFromLinux(1);
    await settle();
    expect(screen.queryByText(WORK)).toBeNull();
    unmount();
  });

  it('go once Chrome opens some other way', async () => {
    const { connection, unmount } = await renderListener();
    connection.scenarios.pageFromLinux(1);
    await findOffer(WORK);
    connection.desktopApp.publishForeign({ instance: ids.work, app: 'chrome', phase: 'opening' });
    await waitFor(() => expect(screen.queryByText(WORK)).toBeNull());
    unmount();
  });

  it('go when a snapshot no longer has them, or the team browser is turned off', async () => {
    const { connection, unmount } = await renderListener();
    connection.scenarios.pageFromLinux(1);
    await findOffer(WORK);
    // While the window is away the page stops waiting; the next snapshot says so.
    connection.scenarios.dropConnection(5);
    connection.scenarios.guestBrowser(false);
    connection.scenarios.guestBrowser(true);
    await waitFor(() => expect(screen.queryByText(WORK)).toBeNull());

    connection.scenarios.pageFromLinux(2);
    await findOffer(PERSONAL);
    connection.scenarios.guestBrowser(false);
    await waitFor(() => expect(screen.queryByText(PERSONAL)).toBeNull());
    unmount();
  });

  it('stay away once put away, until Linux asks again', async () => {
    const { connection, queryClient, user, unmount } = await renderListener();
    connection.scenarios.pageFromLinux(1);
    const offer = await findOffer(WORK);
    await user.click(offer.getByRole('button', { name: '關閉' }));
    await waitFor(() => expect(screen.queryByText(WORK)).toBeNull());
    expect(queryClient.getQueryData(queryKeys.chromeOffers)).toEqual([]);
    await settle();
    expect(screen.queryByText(WORK)).toBeNull();
    connection.scenarios.pageFromLinux(1);
    expect(await findOffer(WORK)).toBeDefined();
    unmount();
  });
});
