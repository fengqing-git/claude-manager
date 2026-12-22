import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { EngineSignIn } from '@/features/engines/authorizations';
import { EngineSteps } from '@/features/engines/EngineSteps';
import { SetupChecklist, setupStepIndex } from '@/features/workspace/SetupChecklist';
import { createMockConnection } from '@/ipc/mock';
import type { EngineAuthorizationState, InstanceView } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountRow } from './AccountRow';
import { AccountSettingsSheet } from './AccountSettingsSheet';
import { ACCOUNT_SETTINGS_SECTIONS } from './accountSettingsSections';

/** Work, on a Mac or on Windows: its browser is the Google Chrome inside its Linux. */
async function work(platform: 'mac' | 'windows' = 'mac') {
  pretendPlatform(platform);
  const connection = createMockConnection({ live: false, latency: 0 });
  const views = await connection.client.call('instance.list', null);
  const view = views.find((each) => each.instance.id === ids.work);
  if (!view) throw new Error('no Work');
  return { connection, view };
}

describe('an account’s browser', () => {
  it.each(['mac', 'windows'] as const)(
    'is its Chrome, opened from the row and its menu (%s)',
    async (platform) => {
      const { connection, view } = await work(platform);
      const call = vi.spyOn(connection.client, 'call');
      const external = vi.spyOn(connection.host, 'openExternal');
      const { user, unmount } = renderWithProviders(<AccountRow view={view} />, { connection });

      await user.click(await screen.findByRole('button', { name: '開啟 Work 的 Chrome' }));
      await waitFor(() =>
        expect(call.mock.calls.filter(([method]) => method === 'browser.open')).toEqual([
          ['browser.open', { instance: ids.work }],
        ]),
      );
      expect(external).not.toHaveBeenCalled();

      await user.click(screen.getByRole('button', { name: 'Work 的動作' }));
      const menu = await screen.findByRole('menu');
      expect(within(menu).getByRole('menuitem', { name: '開啟 Chrome' })).toBeVisible();
      expect(within(menu).queryByRole('menuitem', { name: '關閉瀏覽器' })).toBeNull();
      unmount();
    },
  );

  it('has no local websites among its settings', async () => {
    const { connection } = await work();
    const { unmount } = renderWithProviders(
      <AccountSettingsSheet isOpen onOpenChange={vi.fn()} instanceId={ids.work} />,
      { connection },
    );
    const tabs = await screen.findAllByRole('tab');
    expect(tabs).toHaveLength(ACCOUNT_SETTINGS_SECTIONS.length);
    expect(tabs.map((tab) => tab.textContent)).not.toContain('本機網站');
    unmount();
  });

  it('words the network settings for the sandbox alone', async () => {
    const { connection } = await work();
    const { unmount } = renderWithProviders(
      <AccountSettingsSheet
        isOpen
        onOpenChange={vi.fn()}
        instanceId={ids.work}
        initialSection="connection"
      />,
      { connection },
    );
    expect(await screen.findByRole('switch', { name: '允許沙箱連到區網' })).toBeInTheDocument();
    expect(screen.queryByText(/帳號瀏覽器/)).toBeNull();
    unmount();
  });
});

describe('setup', () => {
  it('has no step for Google Chrome, which installs in the background afterwards', async () => {
    const { connection, view } = await work();
    const installing: InstanceView = {
      ...view,
      status: { ...view.status, setup: { kind: 'running', step: 'claudeCode' } },
    };
    const { unmount } = renderWithProviders(<SetupChecklist view={installing} />, { connection });
    await screen.findByText('下載並安裝 Claude Code');
    expect(screen.queryByText(/Google Chrome/)).toBeNull();
    expect(setupStepIndex({ kind: 'done' })).toBe(3);
    unmount();
  });
});

describe('sign-in', () => {
  function signIn(state: EngineAuthorizationState): EngineSignIn {
    return {
      authorization: { state },
      openPage: vi.fn(),
      submitCode: vi.fn(),
    } as unknown as EngineSignIn;
  }

  it('asks for no code where the page signs in by itself, and opens it again when asked', async () => {
    const { connection } = await work();
    const automatic = signIn({ kind: 'waiting', request: 'request', isAutomatic: true });
    const { user, unmount } = renderWithProviders(
      <EngineSteps engine="cli" signIn={automatic} onCancel={() => {}} />,
      { connection },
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

  it.each(['mac', 'windows'] as const)(
    'takes the code a page shows, and offers that page to no other browser (%s)',
    async (platform) => {
      const { connection } = await work(platform);
      const { unmount } = renderWithProviders(
        <EngineSteps
          engine="cli"
          signIn={signIn({ kind: 'waiting', request: 'request' })}
          onCancel={() => {}}
        />,
        { connection },
      );
      expect(await screen.findByRole('textbox', { name: '驗證碼' })).toBeInTheDocument();
      expect(screen.getAllByRole('button').map((button) => button.textContent)).toEqual([
        '送出',
        '再開一次',
        '取消',
      ]);
      unmount();
    },
  );

  it('says that the account’s Chrome is installed before the page opens in it', async () => {
    const show = async (state: EngineAuthorizationState) => {
      const steps = <EngineSteps engine="cli" signIn={signIn(state)} onCancel={() => {}} />;
      return renderWithProviders(steps, await work()).unmount;
    };
    const hide = await show({ kind: 'starting' });
    expect(await screen.findByRole('button', { name: '取消' })).toBeVisible();
    expect(screen.queryByText(/正在準備這個帳號的 Chrome/)).toBeNull();
    hide();
    const unmount = await show({ kind: 'starting', isPreparingBrowser: true });
    expect(await screen.findByText(/^正在準備這個帳號的 Chrome。.*自動打開頁面。$/)).toBeVisible();
    // Nothing to open yet, and still a way out.
    expect(screen.queryByRole('button', { name: '再開一次' })).toBeNull();
    expect(screen.getByRole('button', { name: '取消' })).toBeVisible();
    unmount();
  });
});
