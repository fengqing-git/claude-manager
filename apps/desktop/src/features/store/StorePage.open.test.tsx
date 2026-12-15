import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { PluginPage } from './detail/PluginPage';
import { StorePage } from './StorePage';

const OPEN = { name: '開啟' };

afterEach(() => {
  window.history.replaceState(null, '', '/');
  toastQueue.clear();
});

/** A quiet mock in the situation `search` in the address sets for the sample store and plugins. */
function connectionAt(search = ''): MockConnection {
  window.history.replaceState(null, '', search ? `/?${search}` : '/');
  return createMockConnection({ live: false, latency: 0 });
}

function renderStore(connection: MockConnection, path: string) {
  return renderWithProviders(<StorePage />, { connection, route: '/store', path });
}

function renderPluginPage(connection: MockConnection, slug: string) {
  return renderWithProviders(<PluginPage />, {
    connection,
    route: '/store/$slug',
    path: `/store/${slug}`,
  });
}

/** An installed plugin's line, by the name on it. */
async function installedRow(name: string): Promise<HTMLElement> {
  const title = await screen.findByText(name, { selector: 'span[title]' });
  const row = title.closest('li');
  if (!row) throw new Error(`no line for ${name}`);
  return row;
}

/** A plugin page's head, once the plugin's name is in it. */
function findHead(name: string): Promise<HTMLElement> {
  return screen.findByRole('region', { name }, { timeout: 3000 });
}

describe('「開啟」 in 「已安裝」', () => {
  it('shows the plugin’s own page, and is there only for a plugin that can show one', async () => {
    const { user, router } = renderStore(connectionAt('plugins=all'), '/store?tab=installed');
    // No page of its own; turned off; stopped by Claude Manager.
    for (const name of ['專注計時', '天氣小幫手', '剪貼簿同步']) {
      expect(within(await installedRow(name)).queryByRole('button', OPEN)).toBeNull();
    }
    await user.click(within(await installedRow('對話匯出')).getByRole('button', OPEN));
    await waitFor(() => expect(router.state.location.pathname).toBe('/plugins/chat-export/main'));
  });

  it('opens it while the store is closed too', async () => {
    const { user, router } = renderStore(connectionAt('store=closed'), '/store');
    await user.click(within(await installedRow('對話匯出')).getByRole('button', OPEN));
    await waitFor(() => expect(router.state.location.pathname).toBe('/plugins/chat-export/main'));
  });
});

describe('「開啟」 on a plugin’s page in the store', () => {
  it('stands beside 更新 once installed, and opens the plugin’s page', async () => {
    const { user, router } = renderPluginPage(connectionAt(), 'chat-export');
    const head = await findHead('對話匯出');
    const open = await within(head).findByRole('button', OPEN);
    expect(within(head).getByRole('button', { name: '更新' })).toBeInTheDocument();
    expect(open.compareDocumentPosition(within(head).getByRole('button', { name: '更新' }))).toBe(
      Node.DOCUMENT_POSITION_FOLLOWING,
    );
    await user.click(open);
    await waitFor(() => expect(router.state.location.pathname).toBe('/plugins/chat-export/main'));
  });

  it('is not there before it is installed', async () => {
    renderPluginPage(connectionAt(), 'team-bridge');
    const head = await findHead('團隊通知橋');
    expect(within(head).getByRole('button', { name: '安裝' })).toBeInTheDocument();
    expect(within(head).queryByRole('button', OPEN)).toBeNull();
  });

  it('is not there for an installed plugin without a page of its own', async () => {
    renderPluginPage(connectionAt('plugins=all'), 'focus-timer');
    const head = await findHead('專注計時');
    await within(head).findByRole('button', { name: '更新' });
    expect(within(head).queryByRole('button', OPEN)).toBeNull();
  });

  it('opens it from what this computer knows while the store is closed', async () => {
    const { user, router } = renderPluginPage(connectionAt('store=closed'), 'chat-export');
    const head = await findHead('對話匯出');
    await user.click(await within(head).findByRole('button', OPEN));
    await waitFor(() => expect(router.state.location.pathname).toBe('/plugins/chat-export/main'));
  });
});
