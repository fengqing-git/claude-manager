import { screen, waitFor, within } from '@testing-library/react';
import type { UserEvent } from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ProxyEditorSheet } from './ProxyEditorSheet';
import { connectionWithChainedSocks5, fill, goThrough, recordCalls } from './proxyTestKit';

const DIRECT = '不經過，直接連線';
const ADD_PROXY = '新增代理伺服器…';
const HY2 = 'hy2://mock-secret@hy.example.net:8443#Hy';
const KCP =
  'vless://0192f7a0-0001-7000-8000-00000000abcd@kcp.example.net:443?type=kcp&security=none';

const connect = () => createMockConnection({ live: false, latency: 0 });

async function openEditor(proxyId?: string, connection = connect()) {
  const calls = recordCalls(connection, [
    'proxy.create',
    'proxy.update',
    'proxy.testDraft',
    'proxy.test',
  ]);
  const view = renderWithProviders(
    <ProxyEditorSheet isOpen onOpenChange={() => {}} proxyId={proxyId} />,
    { connection },
  );
  return { ...view, calls, sheet: await screen.findByRole('dialog') };
}

const button = (sheet: HTMLElement, name: string) => within(sheet).getByRole('button', { name });

/** The 「先經過」 menu of a sheet. */
const frontOf = (sheet: HTMLElement) => within(sheet).findByRole('button', { name: /先經過$/ });

async function chooseFront(user: UserEvent, sheet: HTMLElement, name: string | RegExp) {
  await user.click(await frontOf(sheet));
  await user.click(await screen.findByRole('option', { name }));
  await waitFor(() => expect(screen.queryByRole('listbox')).not.toBeInTheDocument());
}

/** The sheet with this title that opened on top of `sheet`. */
const sheetOver = (sheet: HTMLElement, name: string) =>
  waitFor(() => {
    const top = screen.getAllByRole('dialog', { name }).find((dialog) => dialog !== sheet);
    if (!top) throw new Error(`no sheet “${name}” on top`);
    return top;
  });

/** What a test that worked says; it takes the mock a moment. */
const findResult = (sheet: HTMLElement) =>
  within(sheet).findByText(/^已連線/, {}, { timeout: 3000 });

describe('going through another proxy first', () => {
  it('offers every saved proxy to a new one', async () => {
    const { user, sheet, unmount } = await openEditor();
    const front = await frontOf(sheet);
    expect(front).toHaveTextContent(DIRECT);
    await user.click(front);
    const options = await screen.findAllByRole('option');
    expect(options.map((option) => option.textContent)).toEqual([
      DIRECT,
      'Tokyo 1tokyo1.example.net:1080',
      expect.stringMatching(/^Osaka Home/),
      expect.stringMatching(/^Singapore/),
      expect.stringMatching(/^Taipei/),
      expect.stringMatching(/^Seoul Backup/),
      ADD_PROXY,
    ]);
    unmount();
  });

  it('tests and saves a new proxy through the one chosen', async () => {
    const { user, calls, sheet, unmount } = await openEditor();
    await fill(user, within(sheet).getByLabelText('名稱'), 'Lisbon');
    await fill(user, within(sheet).getByLabelText('位址'), '198.51.100.9');
    await chooseFront(user, sheet, /^Tokyo 1/);
    expect(await frontOf(sheet)).toHaveTextContent('Tokyo 1');

    await user.click(button(sheet, '測試連線'));
    expect(await findResult(sheet)).toHaveTextContent(/ · 經過 Tokyo 1$/);
    const definition = { host: '198.51.100.9', port: 1080, credentials: null, front: ids.tokyo };
    expect(calls.at(-1)).toEqual({ method: 'proxy.testDraft', params: definition });

    await user.click(button(sheet, '新增'));
    await waitFor(() =>
      expect(calls.at(-1)).toEqual({
        method: 'proxy.create',
        params: { name: 'Lisbon', ...definition },
      }),
    );
    unmount();
  });

  it('sends the front of a saved proxy only when it is another one', async () => {
    const connection = connect();
    await goThrough(connection, ids.taipei, ids.tokyo);
    const { user, calls, sheet, unmount } = await openEditor(ids.taipei, connection);
    expect(await frontOf(sheet)).toHaveTextContent('Tokyo 1');
    await user.click(button(sheet, '儲存'));
    await waitFor(() => expect(calls.at(-1)?.params.front).toBe('keep'));

    await chooseFront(user, sheet, /^Singapore/);
    await user.click(button(sheet, '儲存'));
    await waitFor(() => expect(calls.at(-1)?.params.front).toEqual({ set: ids.singapore }));

    await chooseFront(user, sheet, DIRECT);
    await user.click(button(sheet, '儲存'));
    await waitFor(() => expect(calls.at(-1)?.params.front).toBe('clear'));
    expect(calls).toHaveLength(3);
    unmount();
  });

  it('tests a saved proxy another way with what is stored for it', async () => {
    const { user, calls, sheet, unmount } = await openEditor(ids.taipei);
    await user.click(button(sheet, '測試連線'));
    expect(await findResult(sheet)).not.toHaveTextContent('經過');
    expect(calls.at(-1)).toEqual({ method: 'proxy.test', params: { id: ids.taipei } });

    await chooseFront(user, sheet, /^Tokyo 1/);
    // What was found holds for the way before.
    expect(within(sheet).queryByText(/^已連線/)).not.toBeInTheDocument();
    await user.click(button(sheet, '測試連線'));
    expect(await findResult(sheet)).toHaveTextContent(/ · 經過 Tokyo 1$/);
    const nothingTyped = { host: '', port: 0, credentials: null, link: null };
    expect(calls.at(-1)).toEqual({
      method: 'proxy.testDraft',
      params: { ...nothingTyped, saved: ids.taipei, front: ids.tokyo },
    });

    // A new password is tried as typed.
    await user.type(within(sheet).getByLabelText('使用者名稱'), 'demo');
    await user.type(within(sheet).getByLabelText('密碼'), 'pw');
    await user.click(button(sheet, '測試連線'));
    expect(await findResult(sheet)).toBeVisible();
    expect(calls.at(-1)).toEqual({
      method: 'proxy.testDraft',
      params: {
        host: 'tpe.example.org',
        port: 1080,
        credentials: { username: 'demo', password: 'pw' },
        front: ids.tokyo,
      },
    });
    unmount();
  }, 10_000);

  it('says whose connections another way cuts', async () => {
    const { user, sheet, unmount } = await openEditor(ids.singapore);
    await chooseFront(user, sheet, /^Tokyo 1/);
    expect(await within(sheet).findByText('儲存會中斷 Client A 目前的連線')).toBeVisible();
    unmount();
  });

  it('counts the accounts whose proxy goes through this one', async () => {
    const connection = connect();
    await goThrough(connection, ids.singapore, ids.tokyo);
    const { sheet, unmount } = await openEditor(ids.tokyo, connection);
    expect(await within(sheet).findByText('儲存會中斷 Client A 目前的連線')).toBeVisible();
    unmount();
  });

  it('writes the whole way out once more than one server comes first', async () => {
    const connection = connect();
    await goThrough(connection, ids.tokyo, ids.osaka);
    const { user, sheet, unmount } = await openEditor(ids.taipei, connection);
    await chooseFront(user, sheet, /^Osaka Home/);
    expect(await frontOf(sheet)).toHaveTextContent('Osaka Home');
    expect(within(sheet).queryByText(/^這台電腦/)).not.toBeInTheDocument();
    await chooseFront(user, sheet, /^Tokyo 1/);
    expect(within(sheet).getByText('這台電腦 → Osaka Home → Tokyo 1 → Taipei')).toBeVisible();
    unmount();
  });

  it('puts the front node pasted with a proxy right before it', async () => {
    const { connection, proxy } = await connectionWithChainedSocks5();
    const { user, sheet, unmount } = await openEditor(proxy.id, connection);
    await chooseFront(user, sheet, /^Tokyo 1/);
    expect(
      within(sheet).getByText('這台電腦 → Tokyo 1 → 自帶的前置節點 → Static IP'),
    ).toBeVisible();
    unmount();
  });
});

describe('proxies that can’t be chosen to go through', () => {
  it('leaves out the proxy itself and those that go through it already', async () => {
    const connection = connect();
    await goThrough(connection, ids.taipei, ids.tokyo);
    await goThrough(connection, ids.seoul, ids.taipei);
    const { user, sheet, unmount } = await openEditor(ids.tokyo, connection);
    await user.click(await frontOf(sheet));
    const options = await screen.findAllByRole('option');
    expect(options.map((option) => option.textContent)).toEqual([
      DIRECT,
      expect.stringMatching(/^Osaka Home/),
      expect.stringMatching(/^Singapore/),
      ADD_PROXY,
    ]);
    unmount();
  });

  it('leaves the row out while there is no other proxy', async () => {
    const connection = connect();
    const { client } = connection;
    for (const id of [ids.personal, ids.clientA]) {
      await client.call('instance.update', { id, patch: { proxyId: ids.taipei } });
    }
    for (const id of [ids.tokyo, ids.osaka, ids.singapore, ids.seoul]) {
      await client.call('proxy.delete', { id });
    }
    const { sheet, unmount } = await openEditor(ids.taipei, connection);
    expect(button(sheet, '測試連線')).toBeVisible();
    expect(within(sheet).queryByRole('button', { name: /先經過$/ })).not.toBeInTheDocument();
    unmount();
  });

  it('turns the choice off for a saved proxy that is reached over UDP', async () => {
    const { sheet, unmount } = await openEditor(ids.osaka);
    const front = await frontOf(sheet);
    expect(front).toBeDisabled();
    expect(front).toHaveTextContent(DIRECT);
    expect(within(sheet).getByText('Hysteria 2 不能先經過別的代理')).toBeVisible();
    unmount();
  });

  it.each([
    [HY2, 'Hysteria 2 不能先經過別的代理'],
    [KCP, '走 UDP 的代理不能先經過別的代理'],
  ])('never sends a choice made before such a link was pasted: %s', async (link, reason) => {
    const { user, calls, sheet, unmount } = await openEditor();
    await fill(user, within(sheet).getByLabelText('名稱'), 'Over UDP');
    await chooseFront(user, sheet, /^Tokyo 1/);
    const paste = within(sheet).getByLabelText('貼上代理伺服器網址或分享連結');
    await user.click(paste);
    await user.paste(link);
    expect(await within(sheet).findByText(reason)).toBeVisible();
    expect(await frontOf(sheet)).toBeDisabled();
    expect(await frontOf(sheet)).toHaveTextContent(DIRECT);

    // Without the link, the choice is there again.
    await user.click(button(sheet, '移除連結'));
    expect(await frontOf(sheet)).toBeEnabled();
    expect(await frontOf(sheet)).toHaveTextContent('Tokyo 1');
    expect(within(sheet).queryByText(reason)).not.toBeInTheDocument();

    await user.click(paste);
    await user.paste(link);
    expect(await within(sheet).findByText(reason)).toBeVisible();
    await user.click(button(sheet, '新增'));
    await waitFor(() => expect(calls.at(-1)?.method).toBe('proxy.create'));
    expect(calls.at(-1)?.params).toMatchObject({ link, front: null });
    unmount();
  });

  it('clears the front of a saved proxy whose new link is reached over UDP', async () => {
    const connection = connect();
    await goThrough(connection, ids.singapore, ids.tokyo);
    const { user, calls, sheet, unmount } = await openEditor(ids.singapore, connection);
    expect(await frontOf(sheet)).toHaveTextContent('Tokyo 1');
    await user.click(within(sheet).getByLabelText('更換連結'));
    await user.paste(HY2);
    expect(await within(sheet).findByText('Hysteria 2 不能先經過別的代理')).toBeVisible();
    await user.click(button(sheet, '儲存'));
    await waitFor(() => expect(calls.at(-1)?.method).toBe('proxy.update'));
    expect(calls.at(-1)?.params).toMatchObject({ patch: { link: HY2 }, front: 'clear' });
    unmount();
  });

  it('says beside the choice why the background service refuses it', async () => {
    const connection = connect();
    const call = connection.client.call.bind(connection.client);
    const params = { reason: 'servers', proxy: 'Taipei', limit: '8' };
    connection.client.call = (async (method: string, sent: unknown) => {
      if (method === 'proxy.update') {
        throw new DaemonError(apiError('proxy_front_invalid', 'too many servers', params));
      }
      return call(method as never, sent as never);
    }) as typeof connection.client.call;
    const { user, sheet, unmount } = await openEditor(ids.taipei, connection);
    await chooseFront(user, sheet, /^Tokyo 1/);
    await user.click(button(sheet, '儲存'));
    const reason = /^「Taipei」的整條路線最多經過 8 台伺服器/;
    expect(await within(sheet).findByText(reason)).toBeVisible();
    // Another one may do.
    await chooseFront(user, sheet, /^Singapore/);
    expect(within(sheet).queryByText(reason)).not.toBeInTheDocument();
    unmount();
  });
});

describe('the sheet on top of a proxy’s own', () => {
  it('adds the proxy to go through and chooses it', async () => {
    const { user, sheet, unmount } = await openEditor();
    await fill(user, within(sheet).getByLabelText('名稱'), 'Static IP');
    await chooseFront(user, sheet, ADD_PROXY);
    const top = await sheetOver(sheet, '新增代理伺服器');
    // One at a time: what this one goes through is chosen once it is saved.
    expect(button(top, '測試連線')).toBeVisible();
    expect(within(top).queryByRole('button', { name: /先經過$/ })).not.toBeInTheDocument();
    await fill(user, within(top).getByLabelText('名稱'), 'Entry');
    await fill(user, within(top).getByLabelText('位址'), '198.51.100.7');
    await user.click(button(top, '新增'));

    await waitFor(() => expect(top).not.toBeInTheDocument());
    expect(await frontOf(sheet)).toHaveTextContent('Entry');
    expect(within(sheet).getByLabelText('名稱')).toHaveValue('Static IP');
    unmount();
  });

  it('leaves the choice alone when nothing was added', async () => {
    const { user, sheet, unmount } = await openEditor();
    await chooseFront(user, sheet, /^Tokyo 1/);
    await chooseFront(user, sheet, ADD_PROXY);
    const top = await sheetOver(sheet, '新增代理伺服器');
    await user.click(button(top, '取消'));
    await waitFor(() => expect(top).not.toBeInTheDocument());
    expect(await frontOf(sheet)).toHaveTextContent('Tokyo 1');
    unmount();
  });

  it('opens the proxy on the way when that is what fails', async () => {
    const connection = connect();
    await goThrough(connection, ids.taipei, ids.seoul);
    const { user, sheet, unmount } = await openEditor(ids.taipei, connection);
    await user.click(button(sheet, '測試連線'));
    const problem = '前置代理「Seoul Backup」連不上';
    expect(await within(sheet).findByText(problem, {}, { timeout: 3000 })).toBeVisible();

    await user.click(button(sheet, '編輯「Seoul Backup」…'));
    const top = await sheetOver(sheet, '編輯「Seoul Backup」');
    await user.click(button(top, '儲存'));
    await waitFor(() => expect(top).not.toBeInTheDocument());
    // It may work now, so what the test found is gone; the way is the same.
    expect(within(sheet).queryByText(problem)).not.toBeInTheDocument();
    expect(await frontOf(sheet)).toHaveTextContent('Seoul Backup');
    unmount();
  });
});
