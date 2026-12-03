import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { EngineSignIn } from '@/features/engines/authorizations';
import { EngineSteps } from '@/features/engines/EngineSteps';
import { SetupChecklist, setupStepIndex, setupSteps } from '@/features/workspace/SetupChecklist';
import { createMockConnection } from '@/ipc/mock';
import { useInstanceById } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountRow } from './AccountRow';
import { AccountSettingsSheet } from './AccountSettingsSheet';
import { ACCOUNT_SETTINGS_SECTIONS } from './accountSettingsSections';

/** Work, on a Mac (its browser is the Chrome inside its Linux) or on Windows. */
async function work(platform: 'mac' | 'windows' = 'mac') {
  pretendPlatform(platform);
  const connection = createMockConnection({ live: false, latency: 0 });
  const views = await connection.client.call('instance.list', null);
  const view = views.find((each) => each.instance.id === ids.work);
  if (!view) throw new Error('no Work');
  return { connection, view };
}

describe('an account’s browser on a Mac', () => {
  it('opens its Chrome from the row, and offers nothing of the account browser', async () => {
    const { connection, view } = await work();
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
    expect(screen.queryByText(/瀏覽器尚無法開啟/)).toBeNull();

    await user.click(screen.getByRole('button', { name: 'Work 的動作' }));
    const menu = await screen.findByRole('menu');
    expect(within(menu).getByRole('menuitem', { name: '開啟 Chrome' })).toBeVisible();
    expect(within(menu).queryByRole('menuitem', { name: '關閉瀏覽器' })).toBeNull();
    unmount();
  });

  it('has no local websites among its settings', async () => {
    const { connection } = await work();
    const { unmount } = renderWithProviders(
      <AccountSettingsSheet
        isOpen
        onOpenChange={vi.fn()}
        instanceId={ids.work}
        initialSection="localServices"
      />,
      { connection },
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
    const { unmount } = renderWithProviders(
      <AccountSettingsSheet isOpen onOpenChange={vi.fn()} instanceId={ids.work} />,
      { connection },
    );
    await screen.findByRole('switch', { name: '略過權限確認' });
    expect(screen.queryByRole('switch', { name: 'Claude in Chrome' })).toBeNull();
    expect(screen.queryByText('帳號類型')).toBeNull();
    unmount();
  });

  it('words the network settings without an account browser', async () => {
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

describe('setup on a Mac', () => {
  it('installs Google Chrome as a step of its own', () => {
    const steps = setupSteps(true);
    expect(steps).toEqual(['system', 'packages', 'claudeCode', 'browser']);
    expect(setupStepIndex({ kind: 'running', step: 'browser' }, steps)).toBe(3);
    expect(setupStepIndex({ kind: 'done' }, steps)).toBe(4);
    expect(setupSteps(false)).toEqual(['system', 'packages', 'claudeCode']);
    // A step Linux reports is always among them.
    expect(setupSteps(false, { kind: 'running', step: 'browser' })).toContain('browser');
  });

  it.each([
    ['mac', true],
    ['windows', false],
  ] as const)('lists it on %s: %s', async (platform, isListed) => {
    const { connection, view } = await work(platform);
    const installing: InstanceView = {
      ...view,
      status: { ...view.status, setup: { kind: 'running', step: 'claudeCode' } },
    };
    const { unmount } = renderWithProviders(<SetupChecklist view={installing} />, { connection });
    await screen.findByText('下載並安裝 Claude Code');
    expect(screen.queryByText(/Google Chrome/) !== null).toBe(isListed);
    unmount();
  });
});

describe('sign-in on a Mac', () => {
  const waiting = {
    authorization: { state: { kind: 'waiting', request: 'request' } },
    openPage: vi.fn(),
    submitCode: vi.fn(),
  } as unknown as EngineSignIn;

  function Steps() {
    const view = useInstanceById(ids.work);
    return view ? (
      <EngineSteps instance={ids.work} engine="cli" signIn={waiting} onCancel={() => {}} />
    ) : null;
  }

  it('asks for no code', async () => {
    const { connection } = await work();
    const { unmount } = renderWithProviders(<Steps />, { connection });
    expect(await screen.findByText(/不用貼驗證碼/)).toBeInTheDocument();
    expect(screen.queryByRole('textbox', { name: '驗證碼' })).toBeNull();
    unmount();
  });

  it('still asks for it on Windows', async () => {
    const { connection } = await work('windows');
    const { unmount } = renderWithProviders(<Steps />, { connection });
    expect(await screen.findByRole('textbox', { name: '驗證碼' })).toBeInTheDocument();
    unmount();
  });
});
