import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import { pluginIdOf } from '@/ipc/mock/pluginIds';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { failureLog } from './buildText';
import { DeveloperSettings } from './DeveloperSettings';

type Scenario = 'off' | 'on' | 'building' | 'failed' | 'running' | 'disabled';
type Call = (method: MethodName, params: unknown) => Promise<unknown>;

const WEATHER = pluginIdOf('dev--weather-card');
const RADAR = pluginIdOf('dev--quota-radar');

/** The mock reads developer mode's scenario from the address, as the browser preview does. */
function setup(scenario: Scenario, more = '') {
  window.history.replaceState(null, '', `/?dev=${scenario}${more}`);
  const connection = createMockConnection({ live: false, latency: 0 });
  const original = connection.client.call.bind(connection.client) as Call;
  const calls: { method: MethodName; params: unknown }[] = [];
  vi.spyOn(connection.client, 'call').mockImplementation((async (method, params) => {
    calls.push({ method, params });
    return original(method, params);
  }) as typeof connection.client.call);
  const sent = (method: MethodName) =>
    calls.filter((entry) => entry.method === method).map((entry) => entry.params);
  return { ...renderWithProviders(<DeveloperSettings />, { connection }), connection, sent };
}

async function devRow(name: string) {
  const list = await screen.findByRole('list', { name: '從資料夾載入的插件' });
  const item = within(list)
    .getAllByRole('listitem')
    .find((entry) => within(entry).queryByText(name, { selector: 'p[title]' }));
  if (!item) throw new Error(`no row for ${name}`);
  return item;
}

async function modeSwitch() {
  return screen.findByRole('switch', { name: '開發者模式' });
}

beforeEach(() => toastQueue.clear());

afterEach(() => {
  window.history.replaceState(null, '', '/');
});

describe('設定 › 開發者', () => {
  it('off: says the risk and offers nothing to load', async () => {
    const { unmount } = setup('off');
    expect(await modeSwitch()).not.toBeChecked();
    expect(
      screen.getByText('從資料夾載入的插件沒有經過審核，只載入你信得過的程式碼。'),
    ).toBeVisible();
    expect(screen.queryByRole('button', { name: '選擇資料夾…' })).toBeNull();
    expect(screen.queryByRole('list', { name: '從資料夾載入的插件' })).toBeNull();
    unmount();
  });

  it('turns on once the system verified the person, and off without asking', async () => {
    const { user, sent, unmount } = setup('off');
    await user.click(await modeSwitch());
    await waitFor(async () => expect(await modeSwitch()).toBeChecked());
    expect(await screen.findByRole('button', { name: '選擇資料夾…' })).toBeEnabled();

    await user.click(await modeSwitch());
    await waitFor(async () => expect(await modeSwitch()).not.toBeChecked());
    expect(sent('plugin.devSetEnabled')).toEqual([{ enabled: true }, { enabled: false }]);
    unmount();
  });

  it('says why a computer with nothing to verify with can’t turn it on', async () => {
    const { user, unmount } = setup('off', '&presence=unavailable');
    await user.click(await modeSwitch());
    expect(await screen.findByText('這台電腦沒有可用的系統驗證')).toBeVisible();
    expect(screen.getByText(/系統設定 › 使用者與群組/)).toBeVisible();
    expect(await modeSwitch()).not.toBeChecked();
    unmount();
  });

  it('on: loads a plugin from a folder through the install panel', async () => {
    const { user, sent, unmount } = setup('on');
    expect(await modeSwitch()).toBeChecked();
    await user.click(await screen.findByRole('button', { name: '選擇資料夾…' }));

    const sheet = await screen.findByRole('dialog', { name: '安裝「Mobile App」' });
    expect(within(sheet).getByRole('img', { name: '開發中' })).toBeInTheDocument();
    expect(within(sheet).getByText('~/Developer/mobile-app')).toBeVisible();
    expect(sent('plugin.devBuild')).toEqual([{ folder: '/Users/me/Developer/mobile-app' }]);

    await user.click(within(sheet).getByRole('button', { name: '安裝' }));
    expect(await within(sheet).findByText('「Mobile App」已安裝')).toBeVisible();
    expect(sent('plugin.devInstall')).toEqual([{ package: expect.any(String), accounts: [] }]);
    await user.click(within(sheet).getByRole('button', { name: '完成' }));

    const row = await devRow('Mobile App');
    expect(within(row).getByText('mobile-app')).toBeVisible();
    expect(within(row).getByText('~/Developer/mobile-app')).toBeVisible();
    unmount();
  });

  it('building: shows each step and the tools’ newest line, and a cancel ends quietly', async () => {
    const { user, sent, unmount } = setup('building');
    const title = await screen.findByRole('heading', { name: '正在建置「weather-card」' });
    expect(title).toBeVisible();
    const steps = screen.getByRole('list', { name: '建置步驟' });
    expect(within(steps).getByText('檢查，已完成，用了 0.4 秒')).toBeInTheDocument();
    expect(within(steps).getByText('取得依賴，已完成，用了 2.4 秒')).toBeInTheDocument();
    expect(within(steps).getByText('編譯，進行中')).toBeInTheDocument();
    expect(within(steps).getByText('打包，還沒開始')).toBeInTheDocument();
    expect(screen.getByText('Compiling serde v1.0.219')).toBeVisible();
    expect(screen.getByText('正在編譯…')).toBeVisible();
    expect(screen.getByRole('button', { name: '選擇資料夾…' })).toBeDisabled();

    await user.click(screen.getByRole('button', { name: '取消建置' }));
    await waitFor(() =>
      expect(screen.queryByRole('heading', { name: '正在建置「weather-card」' })).toBeNull(),
    );
    expect(sent('plugin.devCancel')).toHaveLength(1);
    expect(screen.queryByText('建置失敗')).toBeNull();
    expect(screen.getByRole('button', { name: '選擇資料夾…' })).toBeEnabled();
    unmount();
  });

  it('failed: says what is missing and how to install it; a loaded plugin keeps running', async () => {
    const { user, connection, unmount } = setup('failed');
    const copy = vi.spyOn(connection.host, 'copyText');
    const reveal = vi.spyOn(connection.host, 'revealInFinder');

    expect(
      await screen.findByRole('heading', { name: 'Rust 1.100.1 少了 wasm32-wasip3' }),
    ).toBeVisible();
    const command = 'rustup target add wasm32-wasip3 --toolchain 1.100.1';
    expect(
      screen.getByText(
        (_, element) => element?.tagName === 'CODE' && element.textContent === command,
      ),
    ).toBeVisible();
    expect(screen.getByText('Claude Manager 不會替你下載或安裝這些工具。')).toBeVisible();
    await user.click(screen.getByRole('button', { name: '複製指令' }));
    expect(copy).toHaveBeenCalledWith(command);

    const row = await devRow('天氣卡片');
    expect(within(row).getByText('執行中')).toBeVisible();
    expect(within(row).getByRole('heading', { name: '編不過，仍在執行上一版' })).toBeVisible();
    expect(within(row).getByText('編譯失敗')).toBeVisible();
    expect(within(row).getByText('mismatched types: expected `u32`, found `&str`')).toBeVisible();
    expect(within(row).getByRole('img', { name: '警告' })).toBeInTheDocument();
    await user.click(
      within(row).getByRole('button', { name: '在 Finder 中顯示 src/lib.rs:42:17' }),
    );
    expect(reveal).toHaveBeenCalledWith('/Users/me/Developer/weather-card/src/lib.rs', [
      '/Users/me/Developer/weather-card',
    ]);

    // The first load's failure can be put away; the plugin's stays while it can't build.
    await user.click(screen.getByRole('button', { name: '關閉' }));
    await waitFor(() =>
      expect(screen.queryByRole('heading', { name: 'Rust 1.100.1 少了 wasm32-wasip3' })).toBeNull(),
    );
    expect(within(row).getByRole('heading', { name: '編不過，仍在執行上一版' })).toBeVisible();
    unmount();
  });

  it('running: follows the auto-reload switch and asks before a build that does more', async () => {
    const { user, sent, unmount } = setup('running');
    const row = await devRow('額度雷達');
    expect(within(row).getByText('quota-radar')).toBeVisible();
    expect(within(row).getByText('1.5.0（第 7 次建置）')).toBeVisible();
    // The state comes from `plugin.list`, which may still be loading.
    expect(await within(row).findByText('執行中')).toBeVisible();

    const auto = within(row).getByRole('switch', { name: '自動重新載入' });
    expect(auto).toBeChecked();
    await user.click(auto);
    await waitFor(() => expect(auto).not.toBeChecked());
    expect(sent('plugin.devSetAutoReload')).toEqual([{ plugin: RADAR, enabled: false }]);

    await user.click(within(row).getByRole('button', { name: '重新載入' }));
    const waiting = await within(row).findByRole('region', { name: /要多做這些事/ });
    expect(sent('plugin.devReload')).toEqual([{ plugin: RADAR }]);
    await user.click(within(waiting).getByRole('button', { name: '允許並安裝' }));
    await waitFor(() =>
      expect(within(row).queryByRole('region', { name: /要多做這些事/ })).toBeNull(),
    );
    expect(sent('plugin.devInstall')).toEqual([{ package: expect.any(String), accounts: [] }]);
    unmount();
  });

  it('disabled: a plugin turned off is started again from its menu', async () => {
    const { user, sent, unmount } = setup('disabled');
    const row = await devRow('天氣卡片');
    expect(await within(row).findByText('已停用')).toBeVisible();
    expect(within(row).getByRole('switch', { name: '自動重新載入' })).not.toBeChecked();

    await user.click(within(row).getByRole('button', { name: '「天氣卡片」的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '啟用' }));
    await waitFor(() => expect(within(row).getByText('執行中')).toBeVisible());
    expect(sent('plugin.setEnabled')).toEqual([{ plugin: WEATHER, enabled: true }]);
    unmount();
  });

  it.each([
    { choice: 'keeps', deleteData: false },
    { choice: 'deletes', deleteData: true },
  ])('removes a plugin and $choice its data as asked', async ({ deleteData }) => {
    const { user, sent, unmount } = setup('running');
    const row = await devRow('額度雷達');
    await user.click(within(row).getByRole('button', { name: '「額度雷達」的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除…' }));

    const dialog = await screen.findByRole('alertdialog', { name: '移除「額度雷達」？' });
    const box = within(dialog).getByRole('checkbox', { name: /一併刪除它的資料/ });
    expect(box).not.toBeChecked();
    if (deleteData) await user.click(box);
    await user.click(within(dialog).getByRole('button', { name: '移除' }));

    // Toasts are alert dialogs too, so wait for this one by itself.
    await waitFor(() => expect(dialog).not.toBeInTheDocument());
    expect(sent('plugin.devRemove')).toEqual([{ plugin: RADAR, deleteData }]);
    expect(await screen.findByText('已移除「額度雷達」')).toBeVisible();
    await waitFor(() =>
      expect(screen.queryByRole('list', { name: '從資料夾載入的插件' })).toBeNull(),
    );
    unmount();
  });
});

describe('failureLog', () => {
  const error = {
    code: 'build_failed',
    severity: 'error',
    message: 'cargo build failed',
    file: null,
    line: null,
    column: null,
  } as const;

  it('leaves the log alone when the app has no words of its own for the failure', () => {
    expect(failureLog({ error, log: 'error[E0308]' }, false)).toBe('error[E0308]');
    expect(failureLog({ error, log: null }, false)).toBeNull();
  });

  it("keeps the tools' message in the log of a failure the app explains", () => {
    expect(failureLog({ error, log: 'error[E0308]' }, true)).toBe(
      'cargo build failed\n\nerror[E0308]',
    );
    expect(failureLog({ error, log: 'error[E0308]\ncargo build failed' }, true)).toBe(
      'error[E0308]\ncargo build failed',
    );
    expect(failureLog({ error, log: null }, true)).toBe('cargo build failed');
    expect(failureLog({ error: null, log: 'output' }, true)).toBe('output');
  });
});
