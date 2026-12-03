import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { WebSources } from '@/features/claudeChat/tools/WebSources';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { useInstances } from '@/ipc/queries';
import type { InstanceId } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LinkAccountProvider, useOpenWebLink } from './webLinks';

const PAGE = 'https://example.com/docs';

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

function setUp(platform: 'mac' | 'windows', account: InstanceId | null = ids.work) {
  pretendPlatform(platform);
  const connection = createMockConnection({ live: false, latency: 0 });
  const call = vi.spyOn(connection.client, 'call');
  const external = vi.spyOn(connection.host, 'openExternal');
  const view = renderWithProviders(<Links account={account} />, { connection });
  const opened = () =>
    call.mock.calls.filter(([method]) => method === 'browser.open').map(([, params]) => params);
  return { ...view, external, opened };
}

describe('links of an account’s terminal and conversation', () => {
  it('opens an account’s web pages in its own Chrome on a Mac', async () => {
    const { user, external, opened, unmount } = setUp('mac');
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
    const { user, connection, external, unmount } = setUp('mac');
    const open = await screen.findByRole('button', { name: 'named' });
    vi.spyOn(connection.client, 'call').mockRejectedValue(
      new DaemonError(apiError('instance_not_running', 'stopped')),
    );
    await user.click(open);
    expect(await screen.findByRole('alertdialog')).toBeInTheDocument();
    expect(external).not.toHaveBeenCalled();
    unmount();
  });

  it('leaves what is no web page to this computer', async () => {
    const { user, external, opened, unmount } = setUp('mac');
    await user.click(await screen.findByRole('button', { name: 'mail' }));
    expect(external).toHaveBeenCalledWith('mailto:someone@example.com');
    expect(opened()).toEqual([]);
    unmount();
  });

  it.each([
    ['an account on Windows', 'windows', ids.work],
    ['no account', 'mac', null],
  ] as const)('opens on this computer for %s, as before', async (_, platform, account) => {
    const { user, external, opened, unmount } = setUp(platform, account);
    await user.click(await screen.findByRole('button', { name: 'named' }));
    await user.click(screen.getByRole('link', { name: /Docs/ }));
    expect(external.mock.calls).toEqual([[PAGE], [PAGE]]);
    expect(opened()).toEqual([]);
    unmount();
  });
});
