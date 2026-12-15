import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { AppLayout } from '@/app/AppLayout';
import { useProgressStore } from '@/features/store/data/installProgress';
import { PluginPage as StorePluginPage } from '@/features/store/detail/PluginPage';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { PluginPage } from './PluginPage';

// jsdom makes no blob: addresses, where the browser preview puts the pages it shows.
const made = Object.getOwnPropertyDescriptor(URL, 'createObjectURL');
const revoked = Object.getOwnPropertyDescriptor(URL, 'revokeObjectURL');

function restore(name: 'createObjectURL' | 'revokeObjectURL', original?: PropertyDescriptor) {
  if (original) Object.defineProperty(URL, name, original);
  else Reflect.deleteProperty(URL, name);
}

beforeEach(() => {
  window.history.replaceState(null, '', '/');
  let count = 0;
  Object.defineProperty(URL, 'createObjectURL', {
    configurable: true,
    value: () => `blob:preview/${++count}`,
  });
  Object.defineProperty(URL, 'revokeObjectURL', { configurable: true, value: () => {} });
});

afterEach(() => {
  restore('createObjectURL', made);
  restore('revokeObjectURL', revoked);
  useProgressStore.setState({ bySlug: {} });
  toastQueue.clear();
});

/** Turns `slug` off as 「已安裝」 in another window would: the daemon tells every window. */
async function turnOff(connection: MockConnection, slug: string) {
  const { plugins } = await connection.client.call('plugin.list', null);
  const plugin = plugins.find((entry) => entry.slug === slug);
  if (!plugin) throw new Error(`${slug} is not installed`);
  await connection.client.call('plugin.setEnabled', { plugin: plugin.id, enabled: false });
}

describe('a plugin with a page of its own, from the store to its page', () => {
  it('joins the sidebar once installed, opens there, and leaves when turned off', async () => {
    const { user, router, connection } = renderWithProviders(<AppLayout />, {
      connection: createMockConnection({ live: false, latency: 0 }),
      path: '/store/team-bridge',
      pages: { '/store/$slug': StorePluginPage, '/plugins/$slug/$page': PluginPage },
    });
    const nav = await screen.findByRole('navigation', { name: '側邊欄' });
    const head = await screen.findByRole('region', { name: '團隊通知橋' }, { timeout: 3000 });
    const entry = { name: /團隊通知橋/ };
    expect(within(nav).queryByRole('link', entry)).toBeNull();
    expect(within(head).queryByRole('button', { name: '開啟' })).toBeNull();

    await user.click(within(head).getByRole('button', { name: '安裝' }));
    const panel = await screen.findByRole('dialog', { name: '安裝「團隊通知橋」' });
    await user.click(await within(panel).findByRole('button', { name: '安裝' }, { timeout: 3000 }));
    await user.click(await within(panel).findByRole('button', { name: '完成' }, { timeout: 5000 }));

    // Installed: its page is in the sidebar, and the store's page opens it too.
    const link = await within(nav).findByRole('link', entry);
    expect(within(head).getByRole('button', { name: '開啟' })).toBeInTheDocument();
    await user.click(link);
    await waitFor(() => expect(router.state.location.pathname).toBe('/plugins/team-bridge/main'));
    expect(await screen.findByTitle('團隊通知橋：團隊通知橋')).toBeInstanceOf(HTMLIFrameElement);
    expect(link).toHaveAttribute('aria-current', 'page');

    // Turned off: the sidebar lets it go, and its page closes for the app's own note.
    await turnOff(connection, 'team-bridge');
    await waitFor(() => expect(within(nav).queryByRole('link', entry)).toBeNull());
    expect(screen.queryByTitle('團隊通知橋：團隊通知橋')).toBeNull();
    expect(document.querySelector('iframe')).toBeNull();
    expect(screen.getByText('插件已停用')).toBeInTheDocument();
  }, 20_000);
});
