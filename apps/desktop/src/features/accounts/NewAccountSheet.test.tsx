import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { useDialogs } from '@/app/dialogs';
import { fill } from '@/features/proxies/proxyTestKit';
import { createMockConnection } from '@/ipc/mock';
import type { NewInstance, ProxyCheck } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { NewAccountSheet } from './NewAccountSheet';

async function openSheet(connection = createMockConnection({ live: false, latency: 0 })) {
  const onOpenChange = vi.fn();
  const view = renderWithProviders(<NewAccountSheet isOpen onOpenChange={onOpenChange} />, {
    connection,
  });
  const sheet = await screen.findByRole('dialog', { name: '新增帳號' });
  return { ...view, sheet, onOpenChange };
}

/** Opens the sheet as the app does: closed, it stays mounted until another dialog opens. */
function Opener() {
  const dialogs = useDialogs();
  return (
    <button type="button" onClick={() => dialogs.open({ kind: 'newAccount' })}>
      open
    </button>
  );
}

async function chooseAddProxy(user: ReturnType<typeof renderWithProviders>['user']) {
  await user.click(screen.getByRole('button', { name: /代理伺服器$/ }));
  await user.click(await screen.findByRole('option', { name: '新增代理伺服器…' }));
  const dialogs = await screen.findAllByRole('dialog');
  const editor = dialogs.at(-1);
  if (!editor || editor.textContent?.includes('建立帳號')) throw new Error('no proxy editor');
  return editor;
}

describe('NewAccountSheet', () => {
  it('keeps the draft while a proxy is added, then selects the new proxy', async () => {
    const { user, sheet, onOpenChange, unmount } = await openSheet();
    await user.type(within(sheet).getByRole('textbox', { name: '名稱' }), 'Side Project');
    await user.click(within(sheet).getByRole('radio', { name: '青色' }));

    const editor = await chooseAddProxy(user);
    await fill(user, within(editor).getByRole('textbox', { name: '名稱' }), 'Lisbon');
    await fill(user, within(editor).getByRole('textbox', { name: '位址' }), '198.51.100.9');
    await user.click(within(editor).getByRole('button', { name: '新增' }));

    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    expect(onOpenChange).not.toHaveBeenCalled();
    expect(within(sheet).getByRole('textbox', { name: '名稱' })).toHaveValue('Side Project');
    expect(within(sheet).getByRole('radio', { name: '青色' })).toBeChecked();
    expect(within(sheet).getByRole('button', { name: /代理伺服器$/ })).toHaveTextContent('Lisbon');
    unmount();
  });

  it('selects the proxy it asked for, not the one added on the way to it', async () => {
    const { user, sheet, unmount } = await openSheet();
    const editor = await chooseAddProxy(user);
    await fill(user, within(editor).getByRole('textbox', { name: '名稱' }), 'Static IP');
    await fill(user, within(editor).getByRole('textbox', { name: '位址' }), '203.0.113.50');
    await user.click(await within(editor).findByRole('button', { name: /先經過$/ }));
    await user.click(await screen.findByRole('option', { name: '新增代理伺服器…' }));

    const front = await waitFor(() => {
      const top = screen
        .getAllByRole('dialog', { name: '新增代理伺服器' })
        .find((dialog) => dialog !== editor);
      if (!top) throw new Error('no second proxy editor');
      return top;
    });
    await fill(user, within(front).getByRole('textbox', { name: '名稱' }), 'Entry');
    await fill(user, within(front).getByRole('textbox', { name: '位址' }), '198.51.100.7');
    await user.click(within(front).getByRole('button', { name: '新增' }));
    await waitFor(() => expect(front).not.toBeInTheDocument());

    await user.click(await within(editor).findByRole('button', { name: '新增' }));
    await waitFor(() => expect(editor).not.toBeInTheDocument());
    const proxy = await within(sheet).findByRole('button', { name: /代理伺服器$/ });
    expect(proxy).toHaveTextContent('Static IP');
    unmount();
  });

  it('comes back unchanged when adding a proxy is cancelled', async () => {
    const { user, sheet, unmount } = await openSheet();
    const proxy = within(sheet).getByRole('button', { name: /代理伺服器$/ });
    // The suggested proxy appears once the proxies have loaded.
    await waitFor(() => expect(proxy.textContent).not.toMatch(/^$|還沒有代理伺服器/));
    const before = proxy.textContent;
    await user.type(within(sheet).getByRole('textbox', { name: '名稱' }), 'Side Project');

    const editor = await chooseAddProxy(user);
    await user.click(within(editor).getByRole('button', { name: '取消' }));

    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    expect(within(sheet).getByRole('textbox', { name: '名稱' })).toHaveValue('Side Project');
    expect(proxy).toHaveTextContent(before ?? '');
    unmount();
  });
});

const LOS_ANGELES: ProxyCheck = {
  exitIp: '203.0.113.7',
  country: 'US',
  location: {
    country: 'United States',
    countryCode: 'US',
    region: 'California',
    city: 'Los Angeles',
    timezone: 'America/Los_Angeles',
    source: 'ipwho.is',
  },
  latencyMs: 80,
};

/** A background service whose proxy tests end when the test says, and what accounts it made. */
function testedByHand() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const original = connection.client.call.bind(connection.client);
  const created: NewInstance[] = [];
  let answer: (check: ProxyCheck) => void = () => {};
  let refuse: (error: Error) => void = () => {};
  const test = new Promise<ProxyCheck>((resolve, reject) => {
    answer = resolve;
    refuse = reject;
  });
  connection.client.call = ((method, params) => {
    if (method === 'proxy.recheck') return test;
    if (method === 'instance.create') created.push(params as NewInstance);
    return original(method, params);
  }) as typeof connection.client.call;
  return { connection, created, answer, refuse };
}

describe('where a new account starts', () => {
  it('waits for the test of an untested proxy, then starts in the time zone found', async () => {
    const { connection, created, answer } = testedByHand();
    const { user, sheet, onOpenChange, unmount } = await openSheet(connection);
    await within(sheet).findByText('正在測試代理的出口位置…');
    await user.type(within(sheet).getByRole('textbox', { name: '名稱' }), 'Coast');
    await user.click(within(sheet).getByRole('button', { name: '建立帳號' }));
    await within(sheet).findByText('正在測試代理的出口位置，測好就建立…');
    expect(created).toEqual([]);

    answer(LOS_ANGELES);
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(created).toHaveLength(1);
    // A country of several time zones: the exit's own, neither its capital's nor this computer's.
    expect(created[0]).toMatchObject({
      timezone: 'America/Los_Angeles',
      locale: 'en_US.UTF-8',
      followProxyRegion: true,
    });
    unmount();
  });

  it('leaves the time zone to its first start when the proxy’s place cannot be found', async () => {
    const { connection, created, refuse } = testedByHand();
    const { user, sheet, onOpenChange, unmount } = await openSheet(connection);
    await user.type(within(sheet).getByRole('textbox', { name: '名稱' }), 'Nowhere');
    refuse(new Error('nothing answered'));
    const note = '還沒測到位置；第一次啟動時會等代理連上，用它的時區';
    await within(sheet).findByText(note);
    await user.click(within(sheet).getByRole('button', { name: '進階' }));
    const timezone = within(sheet).getByRole('combobox', { name: '時區' });
    expect(timezone).toHaveValue('');
    expect(timezone).toHaveAttribute('placeholder', '等代理連上後再定');
    await user.click(within(sheet).getByRole('button', { name: '建立帳號' }));
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(created[0]).toMatchObject({ timezone: null, locale: null, followProxyRegion: true });
    // The sheet is gone by then, so the notice says it again.
    const notice = await screen.findByRole('alertdialog', { name: /^已建立 Nowhere/ });
    expect(notice).toHaveTextContent(note);
    unmount();
  });

  it('needs a time zone from whoever chooses it by hand with nothing measured', async () => {
    const { connection, created, refuse } = testedByHand();
    const { user, sheet, onOpenChange, unmount } = await openSheet(connection);
    await user.type(within(sheet).getByRole('textbox', { name: '名稱' }), 'By hand');
    refuse(new Error('nothing answered'));
    await user.click(within(sheet).getByRole('button', { name: '進階' }));
    const follow = within(sheet).getByRole('switch', { name: '時區與語言跟隨代理伺服器' });
    follow.focus();
    await user.keyboard(' ');
    await user.click(within(sheet).getByRole('button', { name: '建立帳號' }));
    expect(await within(sheet).findByText('請選擇時區。')).toBeVisible();
    expect(created).toEqual([]);

    await user.type(within(sheet).getByRole('combobox', { name: /時區/ }), 'Seoul');
    await user.click(await screen.findByRole('option', { name: 'Asia/Seoul' }));
    await user.click(within(sheet).getByRole('button', { name: '建立帳號' }));
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(created).toMatchObject([{ timezone: 'Asia/Seoul', followProxyRegion: false }]);
    unmount();
  }, 20_000);

  it('is asked again by whoever changes something while it waits', async () => {
    const { connection, created, answer } = testedByHand();
    const { user, sheet, onOpenChange, unmount } = await openSheet(connection);
    const name = within(sheet).getByRole('textbox', { name: '名稱' });
    await user.type(name, 'Cost');
    await user.click(within(sheet).getByRole('button', { name: '建立帳號' }));
    await within(sheet).findByText('正在測試代理的出口位置，測好就建立…');
    await user.clear(name);
    await user.type(name, 'Co');
    answer(LOS_ANGELES);
    await within(sheet).findByText(/^出口在/);
    // Half of the right name must not become the account's.
    expect(created).toEqual([]);

    await user.type(name, 'ast');
    await user.click(within(sheet).getByRole('button', { name: '建立帳號' }));
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(created).toMatchObject([{ name: 'Coast' }]);
    unmount();
  });

  it('creates nothing once the sheet was closed while it waited', async () => {
    const { connection, created, answer } = testedByHand();
    const { user, unmount } = renderWithProviders(<Opener />, { connection });
    await user.click(await screen.findByRole('button', { name: 'open' }));
    const sheet = await screen.findByRole('dialog', { name: '新增帳號' });
    await user.type(within(sheet).getByRole('textbox', { name: '名稱' }), 'Changed my mind');
    await user.click(within(sheet).getByRole('button', { name: '建立帳號' }));
    await within(sheet).findByText('正在測試代理的出口位置，測好就建立…');
    await user.click(within(sheet).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    answer(LOS_ANGELES);
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(created).toEqual([]);
    unmount();
  });
});
