import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { InstalledPlugins } from './InstalledPlugins';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;
type Answer = (method: MethodName, params: unknown, original: Call) => Promise<unknown> | null;

const EXPORT_NOTES = '匯出時可以只挑幾則訊息。\nPDF 的程式碼區塊改用等寬字型，長行會自動換行。';

afterEach(() => {
  window.history.replaceState(null, '', '/');
});

function connect(mode?: 'all'): MockConnection {
  window.history.replaceState(null, '', mode ? `/?plugins=${mode}` : '/');
  return createMockConnection({ live: false, latency: 0 });
}

/** Lets `answer` take the calls it returns a promise for; the mock answers the rest. */
function answerCalls(connection: MockConnection, answer: Answer) {
  const original = connection.client.call.bind(connection.client) as Call;
  return vi
    .spyOn(connection.client, 'call')
    .mockImplementation(
      ((method: MethodName, params: unknown) =>
        answer(method, params, original) ??
        original(method, params)) as typeof connection.client.call,
    );
}

async function pluginRow(name: string) {
  const title = await screen.findByText(name, { selector: 'span[title]' });
  const row = title.closest('li');
  if (!row) throw new Error(`no row for ${name}`);
  return row;
}

describe('what an update brings', () => {
  it('offers 更新內容 beside an update its developer wrote notes for', async () => {
    const connection = connect();
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });
    const exporter = await pluginRow('對話匯出');
    const link = await within(exporter).findByRole('link', { name: '更新內容' });
    expect(within(exporter).getByText('2.3.0 會在背景自動更新')).toBeVisible();
    expect(call).toHaveBeenCalledWith('store.releaseNotes', {
      slug: 'chat-export',
      version: '2.3.0',
      language: 'zh-TW',
    });

    await user.click(link);
    const sheet = await screen.findByRole('dialog', { name: '「對話匯出」這次更新了什麼' });
    expect(within(sheet).getByText('2.2.4')).toBeInTheDocument();
    expect(within(sheet).getByText('2.3.0')).toBeInTheDocument();
    const notes = within(sheet).getByText(/^匯出時可以只挑幾則訊息。/);
    expect(notes.textContent).toBe(EXPORT_NOTES);
    expect(within(sheet).getByText('更新說明由開發者撰寫。')).toBeInTheDocument();
    expect(
      within(sheet)
        .getAllByRole('button')
        .map((button) => button.getAttribute('aria-label') ?? button.textContent),
    ).toEqual(['關閉', '稍後', '立即更新']);

    await user.click(within(sheet).getByRole('button', { name: '立即更新' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(within(exporter).queryByText('有新版本')).toBeNull());
    expect(within(exporter).getByText('2.3.0')).toBeVisible();
    expect(within(exporter).queryByRole('link', { name: '更新內容' })).toBeNull();
    unmount();
  });

  it('closes the notes without updating', async () => {
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection: connect() });
    const exporter = await pluginRow('對話匯出');
    await user.click(await within(exporter).findByRole('link', { name: '更新內容' }));
    const sheet = await screen.findByRole('dialog', { name: '「對話匯出」這次更新了什麼' });
    await user.click(within(sheet).getByRole('button', { name: '稍後' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(within(exporter).getByText('有新版本')).toBeVisible();
    unmount();
  });

  it('shows the notes as the developer typed them, never as markup', async () => {
    const connection = connect();
    const typed = '<img src=x onerror=alert(1)>\n**新功能** [說明](https://example.com)';
    answerCalls(connection, (method, params) =>
      method === 'store.releaseNotes'
        ? Promise.resolve({ version: (params as { version: string }).version, notes: typed })
        : null,
    );
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });
    const exporter = await pluginRow('對話匯出');
    await user.click(await within(exporter).findByRole('link', { name: '更新內容' }));
    const sheet = await screen.findByRole('dialog', { name: '「對話匯出」這次更新了什麼' });
    expect(within(sheet).getByText(/^<img src=x/).textContent).toBe(typed);
    expect(sheet.querySelector('img, strong, a')).toBeNull();
    expect(within(sheet).queryByRole('link')).toBeNull();
    unmount();
  });

  it('leaves out 更新內容 for an update without notes', async () => {
    const connection = connect('all');
    const call = vi.spyOn(connection.client, 'call');
    const { unmount } = renderWithProviders(<InstalledPlugins />, { connection });
    const exporter = await pluginRow('對話匯出');
    await within(exporter).findByRole('link', { name: '更新內容' });
    const timer = await pluginRow('專注計時');
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('store.releaseNotes', {
        slug: 'focus-timer',
        version: '2.1.0',
        language: 'zh-TW',
      }),
    );
    expect(within(timer).getByRole('button', { name: '立即更新' })).toBeVisible();
    expect(within(timer).queryByRole('link', { name: '更新內容' })).toBeNull();
    unmount();
  });

  it('leaves out 更新內容, and says nothing of it, when the store can’t answer', async () => {
    const connection = connect();
    let asked = false;
    answerCalls(connection, (method) => {
      if (method !== 'store.releaseNotes') return null;
      asked = true;
      return Promise.reject(new DaemonError(apiError('server_unreachable', 'sample failure')));
    });
    const { unmount } = renderWithProviders(<InstalledPlugins />, { connection });
    const exporter = await pluginRow('對話匯出');
    await waitFor(() => expect(asked).toBe(true));
    expect(within(exporter).getByRole('button', { name: '立即更新' })).toBeVisible();
    expect(within(exporter).queryByRole('link', { name: '更新內容' })).toBeNull();
    expect(within(exporter).queryByRole('alert')).toBeNull();
    unmount();
  });
});
