import { screen, waitFor, within } from '@testing-library/react';
import type { ReactNode } from 'react';
import { describe, expect, it, vi } from 'vitest';
import type { EngineSignIn } from '@/features/engines/authorizations';
import { EngineSteps } from '@/features/engines/EngineSteps';
import { SetupChecklist, setupStepIndex } from '@/features/workspace/SetupChecklist';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { useInstanceById } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceView, LoginRequest } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountRow } from './AccountRow';
import { AccountSettingsSheet } from './AccountSettingsSheet';
import { ACCOUNT_SETTINGS_SECTIONS } from './accountSettingsSections';

/**
 * Work, on a Mac or on Windows, for someone whose company turned the team browser on (its
 * browser is then the Chrome inside its Linux, except on Windows) or not.
 */
async function work(platform: 'mac' | 'windows' = 'mac', guestBrowser = true) {
  pretendPlatform(platform);
  const connection = createMockConnection({ live: false, latency: 0, guestBrowser });
  const views = await connection.client.call('instance.list', null);
  const view = views.find((each) => each.instance.id === ids.work);
  if (!view) throw new Error('no Work');
  return { connection, view };
}

/** Renders once the window knows which browser the accounts use. */
async function renderKnowing(ui: ReactNode, connection: MockConnection) {
  const view = renderWithProviders(ui, { connection });
  await waitFor(() =>
    expect(view.queryClient.getQueryData(queryKeys.guestBrowser)).not.toBeUndefined(),
  );
  return view;
}

describe('an account’s browser with the team browser', () => {
  it('opens its Chrome from the row, and offers nothing of the account browser', async () => {
    const { connection, view } = await work();
    const call = vi.spyOn(connection.client, 'call');
    const external = vi.spyOn(connection.host, 'openExternal');
    const { user, unmount } = await renderKnowing(<AccountRow view={view} />, connection);

    await user.click(await screen.findByRole('button', { name: '開啟 Work 的 Chrome' }));
    await waitFor(() =>
      expect(call.mock.calls.filter(([method]) => method === 'browser.open')).toEqual([
        ['browser.open', { instance: ids.work }],
      ]),
    );
    expect(external).not.toHaveBeenCalled();
    expect(screen.queryByText(/瀏覽器尚無法開啟/)).toBeNull();

    await user.click(screen.getByRole('button', { name: 'Work 的動作' }));
    const menu = await screen.findByRole('menu');
    expect(within(menu).getByRole('menuitem', { name: '開啟 Chrome' })).toBeVisible();
    expect(within(menu).queryByRole('menuitem', { name: '關閉瀏覽器' })).toBeNull();
    unmount();
  });

  it('has no local websites among its settings', async () => {
    const { connection } = await work();
    const { unmount } = await renderKnowing(
      <AccountSettingsSheet
        isOpen
        onOpenChange={vi.fn()}
        instanceId={ids.work}
        initialSection="localServices"
      />,
      connection,
    );
    const tabs = await screen.findAllByRole('tab');
    expect(tabs).toHaveLength(ACCOUNT_SETTINGS_SECTIONS.length - 1);
    expect(tabs.map((tab) => tab.textContent)).not.toContain('本機網站');
    // Asked for a section it does not have, the sheet shows the first one.
    expect(screen.getByRole('tabpanel', { name: '一般' })).toBeInTheDocument();
    unmount();
  });

  it('offers no Claude in Chrome, which needs the account browser', async () => {
    const { connection } = await work();
    // Work's sessions start with Claude in Chrome: on, it stays, so it can be turned off.
    await connection.client.call('instance.update', {
      id: ids.work,
      patch: { claudeOptions: [] },
    });
    const { unmount } = await renderKnowing(
      <AccountSettingsSheet isOpen onOpenChange={vi.fn()} instanceId={ids.work} />,
      connection,
    );
    await screen.findByRole('switch', { name: '略過權限確認' });
    expect(screen.queryByRole('switch', { name: 'Claude in Chrome' })).toBeNull();
    expect(screen.queryByText('帳號類型')).toBeNull();
    unmount();
  });

  it('words the network settings without an account browser', async () => {
    const { connection } = await work();
    const { unmount } = await renderKnowing(
      <AccountSettingsSheet
        isOpen
        onOpenChange={vi.fn()}
        instanceId={ids.work}
        initialSection="connection"
      />,
      connection,
    );
    expect(await screen.findByRole('switch', { name: '允許沙箱連到區網' })).toBeInTheDocument();
    expect(screen.queryByText(/帳號瀏覽器/)).toBeNull();
    unmount();
  });
});

describe('the team browser turning on and off while the app is open', () => {
  it('changes the row and the settings that show, with no reload', async () => {
    const { connection, view } = await work('mac', false);
    const { unmount } = await renderKnowing(
      <>
        <AccountRow view={view} />
        <AccountSettingsSheet
          isOpen
          onOpenChange={vi.fn()}
          instanceId={ids.work}
          initialSection="connection"
        />
      </>,
      connection,
    );
    const tabs = async () => (await screen.findAllByRole('tab')).map((tab) => tab.textContent);
    // The row is behind the sheet, out of reach while it is open.
    const rowButton = (name: string) => screen.findByRole('button', { name, hidden: true });
    expect(await rowButton('開啟 Work 的瀏覽器')).toBeInTheDocument();
    expect(await tabs()).toContain('本機網站');
    expect(screen.getByRole('switch', { name: '允許沙箱與帳號瀏覽器連到區網' })).toBeVisible();

    connection.scenarios.guestBrowser(true);
    expect(await rowButton('開啟 Work 的 Chrome')).toBeInTheDocument();
    expect(await screen.findByRole('switch', { name: '允許沙箱連到區網' })).toBeVisible();
    expect(await tabs()).not.toContain('本機網站');

    connection.scenarios.guestBrowser(false);
    expect(await rowButton('開啟 Work 的瀏覽器')).toBeInTheDocument();
    await waitFor(async () => expect(await tabs()).toContain('本機網站'));
    unmount();
  });
});

describe('setup with the team browser', () => {
  it('has no step for Google Chrome, which installs in the background afterwards', async () => {
    const { connection, view } = await work();
    const installing: InstanceView = {
      ...view,
      status: { ...view.status, setup: { kind: 'running', step: 'claudeCode' } },
    };
    const { unmount } = await renderKnowing(<SetupChecklist view={installing} />, connection);
    await screen.findByText('下載並安裝 Claude Code');
    expect(screen.queryByText(/Google Chrome/)).toBeNull();
    expect(setupStepIndex({ kind: 'done' })).toBe(3);
    unmount();
  });
});

describe('sign-in with the team browser', () => {
  function signIn(isAutomatic: boolean): EngineSignIn {
    return {
      authorization: {
        state: { kind: 'waiting', request: 'request', ...(isAutomatic ? { isAutomatic } : {}) },
      },
      openPage: vi.fn(),
      submitCode: vi.fn(),
    } as unknown as EngineSignIn;
  }

  function Steps() {
    const view = useInstanceById(ids.work);
    return view ? (
      <EngineSteps instance={ids.work} engine="cli" signIn={signIn(false)} onCancel={() => {}} />
    ) : null;
  }

  const request: LoginRequest = {
    requestId: 'request',
    instance: ids.work,
    url: 'https://claude.ai/oauth/authorize?code=true&state=private-test',
    createdAt: '2026-12-03T10:00:00Z',
  };

  it('asks for no code where the page signs in by itself, and opens it again when asked', async () => {
    const { connection } = await work();
    const automatic = signIn(true);
    const { user, unmount } = await renderKnowing(
      <EngineSteps instance={ids.work} engine="cli" signIn={automatic} onCancel={() => {}} />,
      connection,
    );
    expect(await screen.findByText(/不用貼驗證碼/)).toBeInTheDocument();
    expect(screen.queryByRole('textbox', { name: '驗證碼' })).toBeNull();
    // A Chrome window closed meanwhile need not cost the sign-in.
    expect(
      screen.getByText('Chrome 的頁面不見了？按「再開一次」就好，不用取消重來。'),
    ).toBeVisible();
    await user.click(screen.getByRole('button', { name: '再開一次' }));
    expect(automatic.openPage).toHaveBeenCalledTimes(1);
    unmount();
  });

  it('offers the link to copy while Chrome in Linux is not there, from when it is turned on', async () => {
    const { connection } = await work('mac', false);
    const { queryClient, unmount } = await renderKnowing(<Steps />, connection);
    queryClient.setQueryData(queryKeys.logins, [request]);
    expect(await screen.findByRole('textbox', { name: '驗證碼' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '拷貝登入連結' })).toBeNull();
    connection.scenarios.guestBrowser(true);
    expect(await screen.findByRole('button', { name: '拷貝登入連結' })).toBeVisible();
    unmount();
  });

  it('still asks for it on Windows', async () => {
    const { connection } = await work('windows');
    const { queryClient, unmount } = await renderKnowing(<Steps />, connection);
    queryClient.setQueryData(queryKeys.logins, [request]);
    expect(await screen.findByRole('textbox', { name: '驗證碼' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '拷貝登入連結' })).toBeNull();
    unmount();
  });
});
