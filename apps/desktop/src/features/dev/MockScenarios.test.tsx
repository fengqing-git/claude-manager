import { screen, within } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { readFolderPrefs, rememberFolderPrefs } from '@/features/claudeChat/prefs/folderPrefs';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { MockScenarios } from './MockScenarios';

it('has a Worktree group on the developer page, each row making its own call', async () => {
  const connection = createMockConnection({ live: false, latency: 0 });
  const { scenarios } = connection;
  const folder = vi.spyOn(scenarios, 'worktreeFolder');
  const failStart = vi.spyOn(scenarios, 'failNextWorktree');
  const work = vi.spyOn(scenarios, 'worktreeWork');
  const failRemoval = vi.spyOn(scenarios, 'failNextWorktreeRemoval');
  const { user, unmount } = renderWithProviders(<MockScenarios />, { connection });

  const group = await screen.findByRole('region', { name: 'Worktree' });
  const press = async (label: string) => {
    const row = within(group).getByText(label).closest<HTMLElement>('[data-layout]');
    if (!row) throw new Error(`no row for ${label}`);
    await user.click(within(row).getByRole('button', { name: '執行' }));
  };
  expect(within(group).getAllByRole('button')).toHaveLength(8);

  await press('資料夾是 git 儲存庫，有三個 worktree');
  await press('資料夾是 git 儲存庫，還沒有 worktree');
  await press('「.claude/worktrees/」還沒被 git 忽略');
  await press('資料夾不是 git 儲存庫');
  expect(folder.mock.calls).toEqual([['repository'], ['empty'], ['notIgnored'], ['notRepository']]);

  await press('讓下一次建立 worktree 失敗');
  expect(failStart).toHaveBeenCalledTimes(1);

  await press('新 worktree 裡的對話會留下變更與 commit');
  await press('新 worktree 保持乾淨');
  expect(work.mock.calls).toEqual([[true], [false]]);

  await press('讓下一次移除 worktree 失敗');
  expect(failRemoval).toHaveBeenCalledTimes(1);
  unmount();
});

it('lists the words a mock chat plays, and runs its two chat switches', async () => {
  const connection = createMockConnection({ live: false, latency: 0 });
  const failSubmit = vi.spyOn(connection.scenarios, 'failNextSubmit');
  rememberFolderPrefs('work', '/Users/me/Developer/app', { model: 'opus', mode: 'auto' });
  const { user, unmount } = renderWithProviders(<MockScenarios />, { connection });

  const group = await screen.findByRole('region', { name: '對話劇本（在模擬的對話裡輸入）' });
  for (const words of ['「慢」或 slow', '「工具」或 tools', '「權限」或 permission', '「計畫」']) {
    expect(within(group).getByText((text) => text.startsWith(words))).toBeInTheDocument();
  }
  expect(within(group).getAllByRole('button', { name: '執行' })).toHaveLength(2);
  const press = async (label: string) => {
    const row = within(group).getByText(label).closest<HTMLElement>('[data-layout]');
    if (!row) throw new Error(`no row for ${label}`);
    await user.click(within(row).getByRole('button', { name: '執行' }));
  };

  await press('下一則訊息送出失敗');
  expect(failSubmit).toHaveBeenCalledTimes(1);

  await press('清除各資料夾記住的模型、強度與模式');
  expect(readFolderPrefs('work', '/Users/me/Developer/app')).toEqual({
    model: null,
    effort: null,
    mode: null,
  });
  unmount();
  connection.dispose();
});

it('has a group for the chat view’s second batch: two words, six runs and five switches', async () => {
  const connection = createMockConnection({ live: false, latency: 0 });
  const { scenarios } = connection;
  const calls = {
    failFiles: vi.spyOn(scenarios, 'failNextFileList'),
    partialFiles: vi.spyOn(scenarios, 'partialNextFileList'),
    blockFill: vi.spyOn(scenarios, 'blockNextFill'),
    drop: vi.spyOn(scenarios, 'dropFiles'),
    fast: vi.spyOn(scenarios, 'fastMode'),
    styles: vi.spyOn(scenarios, 'outputStyles'),
    billing: vi.spyOn(scenarios, 'billedByUsage'),
  };
  const { user, unmount } = renderWithProviders(<MockScenarios />, { connection });

  const group = await screen.findByRole('region', { name: '對話：第二批' });
  expect(within(group).getByText(/^輸入「尋找」或 find/)).toBeInTheDocument();
  expect(within(group).getByText(/^輸入「背景」或 background/)).toBeInTheDocument();
  expect(within(group).getAllByRole('button', { name: '執行' })).toHaveLength(6);
  const press = async (label: string) => {
    const row = within(group).getByText(label).closest<HTMLElement>('[data-layout]');
    if (!row) throw new Error(`no row for ${label}`);
    await user.click(within(row).getByRole('button', { name: '執行' }));
  };
  await press('下一次 @ 檔案清單失敗');
  await press('下一次 @ 檔案清單只列出一部分');
  await press('下一則含 @ 的訊息被終端機裡的對話框擋住');
  await press('拖入共用資料夾裡的檔案');
  await press('拖入共用資料夾外的檔案');
  await press('拖入共用資料夾外的圖片（App 只拿得到路徑）');
  expect(calls.failFiles).toHaveBeenCalledTimes(1);
  expect(calls.partialFiles).toHaveBeenCalledTimes(1);
  expect(calls.blockFill).toHaveBeenCalledTimes(1);
  expect(calls.drop.mock.calls).toEqual([['shared'], ['outside'], ['image']]);

  const toggle = (name: string) => within(group).getByRole('switch', { name });
  expect(within(group).getAllByRole('switch')).toHaveLength(5);
  const refused = toggle('快速模式：CLI 拒絕，需要用量額度（切換）');
  const silent = toggle('快速模式：CLI 不回任何文字（切換）');
  await user.click(refused);
  expect(refused).toBeChecked();
  // One answer at a time: the CLI cannot both refuse and say nothing.
  await user.click(silent);
  expect(silent).toBeChecked();
  expect(refused).not.toBeChecked();
  await user.click(silent);
  expect(calls.fast.mock.calls).toEqual([['refused'], ['silent'], ['ok']]);

  const locked = toggle('輸出風格由組織鎖定（切換）');
  await user.click(locked);
  await user.click(toggle('輸出風格清單不完整（切換）'));
  expect(locked).not.toBeChecked();
  expect(calls.styles.mock.calls).toEqual([['locked'], ['partial']]);

  const billing = toggle('依用量計費的帳號，摘要顯示花費（切換）');
  await user.click(billing);
  expect(billing).toBeChecked();
  expect(calls.billing.mock.calls).toEqual([[true]]);
  expect(scenarios.chatSwitches()).toEqual({
    fastMode: 'ok',
    outputStyles: 'partial',
    isBilledByUsage: true,
  });
  unmount();
  connection.dispose();
});

it('has a phone remote group with every state the mock starts from and what phones do', async () => {
  const connection = createMockConnection({ live: false, latency: 0 });
  const { scenarios } = connection;
  const scenario = vi.spyOn(scenarios, 'phoneRemote');
  const scans = vi.spyOn(scenarios, 'phoneScans');
  const withdraws = vi.spyOn(scenarios, 'phoneWithdraws');
  const timesOut = vi.spyOn(scenarios, 'phoneRequestTimesOut');
  const signsIn = vi.spyOn(scenarios, 'newPhoneSignsIn');
  const failing = vi.spyOn(scenarios, 'failPhoneSignOuts');
  const { user, unmount } = renderWithProviders(<MockScenarios />, { connection });

  const group = await screen.findByRole('region', { name: '手機遙控' });
  const press = async (label: string) => {
    const row = within(group).getByText(label).closest<HTMLElement>('[data-layout]');
    if (!row) throw new Error(`no row for ${label}`);
    await user.click(within(row).getByRole('button', { name: '執行' }));
  };
  expect(within(group).getAllByRole('button', { name: '執行' })).toHaveLength(22);

  await press('有新的手機登入了會員帳戶');
  await press('同時連線的裝置太多');
  await press('伺服器暫停手機遙控');
  expect(scenario.mock.calls).toEqual([['newPhone'], ['deviceLimit'], ['serverPaused']]);
  await press('手機掃描 QR 碼');
  await press('另一支手機登入會員帳戶');
  await press('要求配對的手機取消');
  await press('要求配對逾時');
  expect(scans).toHaveBeenCalledTimes(1);
  expect(withdraws).toHaveBeenCalledTimes(1);
  expect(timesOut).toHaveBeenCalledTimes(1);
  expect(signsIn).toHaveBeenCalledTimes(1);

  await user.click(within(group).getByRole('switch', { name: '「讓它登出」會失敗' }));
  expect(failing.mock.calls).toEqual([[true]]);
  unmount();
});

it('picks what decides the new conversation engine phones need, in the phone remote group', async () => {
  const connection = createMockConnection({ live: false, latency: 0 });
  const engine = vi.spyOn(connection.scenarios, 'chatEngine');
  const { user, unmount } = renderWithProviders(<MockScenarios />, { connection });
  const group = await screen.findByRole('region', { name: '手機遙控' });
  const picker = within(group).getByRole('button', { name: /新版對話引擎/ });
  expect(picker).toHaveTextContent('建置預設關著');
  await user.click(picker);
  await user.click(await screen.findByRole('option', { name: '伺服器暫停' }));
  expect(engine.mock.calls).toEqual([['paused']]);
  expect(picker).toHaveTextContent('伺服器暫停');
  expect(
    (await connection.client.call('chat.hello', { protocol: 1, capabilities: [] })).engine,
  ).toEqual({ isOn: false, reason: 'server' });
  unmount();
});
