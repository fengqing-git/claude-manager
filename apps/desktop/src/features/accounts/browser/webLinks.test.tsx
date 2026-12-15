import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { WebSources } from '@/features/claudeChat/tools/WebSources';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { useInstances } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceId } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { LinkAccountProvider, useOpenWebLink } from './webLinks';

const PAGE = 'https://example.com/docs';

afterEach(() => toastQueue.clear());

function Links({ account }: { account: InstanceId | null }) {
  const { data } = useInstances();
  const open = useOpenWebLink();
  if (!data) return null;
  return (
    <LinkAccountProvider value={account}>
      <button type="button" onClick={() => open(PAGE, account)}>
        named
      </button>
      <button type="button" onClick={() => open('mailto:someone@example.com', account)}>
        mail
      </button>
      <WebSources sources={[{ title: 'Docs', url: PAGE }]} />
    </LinkAccountProvider>
  );
}

/** Links of an account on a Mac or Windows, with the team browser on or off. */
async function setUp(
  platform: 'mac' | 'windows',
  account: InstanceId | null = ids.work,
  guestBrowser = true,
) {
  pretendPlatform(platform);
  const connection = createMockConnection({ live: false, latency: 0, guestBrowser });
  const call = vi.spyOn(connection.client, 'call');
  const external = vi.spyOn(connection.host, 'openExternal');
  const view = renderWithProviders(<Links account={account} />, { connection });
  await waitFor(() =>
    expect(view.queryClient.getQueryData(queryKeys.guestBrowser)).not.toBeUndefined(),
  );
  const opened = () =>
    call.mock.calls.filter(([method]) => method === 'browser.open').map(([, params]) => params);
  return { ...view, external, opened };
}

describe('links of an account’s terminal and conversation', () => {
  it('opens an account’s web pages in its own Chrome with the team browser', async () => {
    const { user, external, opened, unmount } = await setUp('mac');
    await user.click(await screen.findByRole('button', { name: 'named' }));
    // The surrounding account stands in where none is named.
    await user.click(screen.getByRole('link', { name: /Docs/ }));
    await waitFor(() =>
      expect(opened()).toEqual([
        { instance: ids.work, url: PAGE },
        { instance: ids.work, url: PAGE },
      ]),
    );
    expect(external).not.toHaveBeenCalled();
    unmount();
  });

  it('says why a page could not be opened in Chrome, never opening it here instead', async () => {
    const { user, connection, external, unmount } = await setUp('mac');
    const open = await screen.findByRole('button', { name: 'named' });
    vi.spyOn(connection.client, 'call').mockRejectedValue(
      new DaemonError(apiError('instance_not_running', 'stopped')),
    );
    await user.click(open);
    expect(await screen.findByRole('alertdialog')).toBeInTheDocument();
    expect(external).not.toHaveBeenCalled();
    unmount();
  });

  it('leaves a Chrome another Claude Manager shows to the question about taking it over', async () => {
    const { user, connection, external, unmount } = await setUp('mac');
    const open = await screen.findByRole('button', { name: 'named' });
    const call = vi
      .spyOn(connection.client, 'call')
      .mockRejectedValue(
        new DaemonError(
          apiError('busy', 'already open for this account', { reason: 'open_elsewhere' }),
        ),
      );
    await user.click(open);
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('browser.open', { instance: ids.work, url: PAGE }),
    );
    await act(async () => {});
    expect(toastQueue.visibleToasts).toHaveLength(0);
    expect(external).not.toHaveBeenCalled();
    unmount();
  });

  it('leaves what is no web page to this computer', async () => {
    const { user, external, opened, unmount } = await setUp('mac');
    await user.click(await screen.findByRole('button', { name: 'mail' }));
    expect(external).toHaveBeenCalledWith('mailto:someone@example.com');
    expect(opened()).toEqual([]);
    unmount();
  });

  it.each([
    ['an account without the team browser', 'mac', ids.work, false],
    ['an account on Windows', 'windows', ids.work, true],
    ['no account', 'mac', null, true],
  ] as const)('opens on this computer for %s, as before', async (_, platform, account, guest) => {
    const { user, external, opened, unmount } = await setUp(platform, account, guest);
    await user.click(await screen.findByRole('button', { name: 'named' }));
    await user.click(screen.getByRole('link', { name: /Docs/ }));
    expect(external.mock.calls).toEqual([[PAGE], [PAGE]]);
    expect(opened()).toEqual([]);
    unmount();
  });

  it('goes where the team browser says at the click, not where it was when drawn', async () => {
    const { user, connection, queryClient, external, opened, unmount } = await setUp(
      'mac',
      ids.work,
      false,
    );
    await user.click(await screen.findByRole('button', { name: 'named' }));
    expect(external.mock.calls).toEqual([[PAGE]]);
    connection.scenarios.guestBrowser(true);
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.guestBrowser)).toBe(true));
    await user.click(screen.getByRole('button', { name: 'named' }));
    await waitFor(() => expect(opened()).toEqual([{ instance: ids.work, url: PAGE }]));
    expect(external).toHaveBeenCalledTimes(1);
    unmount();
  });
});
