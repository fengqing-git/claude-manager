import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type {
  DevLogLine,
  DevLogs,
  DevLogsQuery,
  InstalledPlugin,
  PluginLogLevel,
  PluginUsage,
} from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { devKeys } from '../devKeys';
import { DevToolsSheet, type DevToolsView } from './DevToolsSheet';

const PLUGIN: InstalledPlugin = {
  id: 'dev-focus-timer',
  slug: 'dev--focus-timer',
  name: 'Focus Timer',
  version: '0.3.0',
  build: 12,
  kind: 'app',
  native: false,
  tier: 'regular',
  publisher: null,
  enabled: true,
  state: 'running',
  blocked: null,
  accounts: [],
  folders: [],
  abilities: { sees: [], does: [], connects: [] },
  placements: [],
  update: null,
  maintenance: false,
  installedAt: '2026-12-12T02:00:00Z',
  updatedAt: '2026-12-12T02:00:00Z',
  dev: { slug: 'focus-timer', folder: '/Users/dev/focus-timer' },
};

function line(seq: number, level: PluginLogLevel, message: string): DevLogLine {
  const second = String(seq % 60).padStart(2, '0');
  return { seq, at: `2026-12-12T03:04:${second}.000Z`, level, message };
}

/** Lines 1 to `count`, each saying its number. */
function numbered(count: number): DevLogLine[] {
  const seqs = Array.from({ length: count }, (_, index) => index + 1);
  return seqs.map((seq) => line(seq, 'info', `line ${seq}`));
}

/** The text of each element, in order. */
const textsOf = (elements: HTMLElement[]) => elements.map((element) => element.textContent);

const FIRST_LINES = [
  line(1, 'info', 'timer started'),
  line(2, 'debug', 'tick'),
  line(3, 'warn', 'timer is slow'),
  line(4, 'info', '<b>bold</b>'),
];

const USAGE: PluginUsage = {
  plugin: PLUGIN.id,
  since: '2026-12-12T02:00:00Z',
  methods: [
    {
      method: 'accounts.list',
      calls: 128,
      denied: [{ reason: 'denied:permission', count: 2 }],
      rateLimited: 0,
    },
    { method: 'storage.set', calls: 40, denied: [], rateLimited: 3 },
  ],
  resources: {
    cpuPercent: 3.2,
    memoryBytes: 48 * 1024 * 1024,
    memoryLimitBytes: 256 * 1024 * 1024,
    busyLimitMs: 200,
    runningSince: '2026-12-12T02:00:00Z',
    restarts: 2,
    lastRestart: { at: '2026-12-12T02:30:00Z', reason: 'exited with status 101' },
    timeouts: 1,
  },
  events: [
    { kind: 'account.usage', at: '2026-12-12T03:00:02Z' },
    { kind: 'session.message', at: '2026-12-12T03:00:01Z' },
  ],
};

/** A quiet mock daemon whose plugin log grows as a test writes to `log.lines`. */
function daemonWith(lines: DevLogLine[]) {
  const log = {
    lines: [...lines],
    /** The next answer after a line says the lines before it were no longer kept. */
    skips: false,
  };
  const connection = createMockConnection({ live: false, latency: 0 });
  const call = connection.client.call.bind(connection.client);
  vi.spyOn(connection.client, 'call').mockImplementation((async (
    method: string,
    params: unknown,
  ) => {
    if (method === 'plugin.devLogs') {
      const { after = 0 } = params as DevLogsQuery;
      const answer: DevLogs = {
        lines: log.lines.filter((each) => each.seq > after),
        last: log.lines.at(-1)?.seq ?? 0,
        skipped: log.skips && after > 0,
      };
      if (after > 0) log.skips = false;
      return answer;
    }
    if (method === 'plugin.devUsage') return USAGE;
    return call(method as never, params as never);
  }) as never);
  return { connection, log };
}

function openTools(view?: DevToolsView, lines: DevLogLine[] = FIRST_LINES) {
  const { connection, log } = daemonWith(lines);
  const rendered = renderWithProviders(
    <DevToolsSheet plugin={PLUGIN} view={view} isOpen onOpenChange={() => {}} />,
    { connection },
  );
  /** Asks for new lines now instead of at the next second. */
  const poll = () =>
    act(() => rendered.queryClient.refetchQueries({ queryKey: devKeys.logs(PLUGIN.id) }));
  return { ...rendered, log, poll };
}

/** The log, once its first lines are in. */
async function shownLog(first = 'timer started') {
  const log = await screen.findByRole('log', { name: '記錄' });
  await within(log).findByText(first);
  return log;
}

describe('DevToolsSheet', () => {
  it('opens on the log: the newest lines with their level, as plain text', async () => {
    const { unmount } = openTools();
    expect(await screen.findByRole('tab', { name: '記錄' })).toHaveAttribute(
      'aria-selected',
      'true',
    );
    const log = await shownLog();
    expect(within(log).getByText('<b>bold</b>')).toBeVisible();
    expect(log.querySelector('b')).toBeNull();
    expect(log).toHaveTextContent(/WARN\s*timer is slow/);
    expect(screen.getByText('4 行')).toBeVisible();
    expect(screen.getByText('focus-timer')).toBeVisible();
    expect(screen.getByText('0.3.0（第 12 次建置）')).toBeVisible();
    expect(screen.getByRole('img', { name: '開發中' })).toBeVisible();
    unmount();
  });

  it('finds lines by their words in any case and marks what it found', async () => {
    const { user, unmount } = openTools();
    const log = await shownLog();
    await user.type(screen.getByRole('searchbox', { name: '搜尋記錄' }), 'TIMER');
    await waitFor(() => expect(log).not.toHaveTextContent('tick'));
    expect(log).toHaveTextContent('timer started');
    expect(log).toHaveTextContent('timer is slow');
    expect(textsOf([...log.querySelectorAll('mark')])).toEqual(['timer', 'timer']);
    expect(screen.getByText('符合 2 行，共 4 行')).toBeVisible();
    unmount();
  });

  it('shows only the levels chosen', async () => {
    const { user, unmount } = openTools();
    const log = await shownLog();
    const info = screen.getByRole('button', { name: '資訊' });
    expect(info).toHaveAttribute('aria-pressed', 'true');
    await user.click(info);
    expect(info).toHaveAttribute('aria-pressed', 'false');
    expect(log).not.toHaveTextContent('timer started');
    expect(log).not.toHaveTextContent('<b>bold</b>');
    expect(log).toHaveTextContent('tick');
    expect(log).toHaveTextContent('timer is slow');
    unmount();
  });

  it('clears the screen, and lines written after it still come in', async () => {
    const { user, log: written, poll, unmount } = openTools();
    const log = await shownLog();
    await user.click(screen.getByRole('button', { name: '清除畫面' }));
    expect(log).not.toHaveTextContent('timer started');
    expect(within(log).getByText('畫面已清除')).toBeVisible();
    written.lines.push(line(5, 'error', 'timer crashed'));
    await poll();
    expect(await within(log).findByText('timer crashed')).toBeVisible();
    expect(log).not.toHaveTextContent('timer started');
    expect(log).not.toHaveTextContent('tick');
    unmount();
  });

  it('copies the lines it shows as text', async () => {
    const { user, connection, unmount } = openTools();
    const copy = vi.spyOn(connection.host, 'copyText');
    await shownLog();
    await user.click(screen.getByRole('button', { name: '偵錯' }));
    await user.click(screen.getByRole('button', { name: '資訊' }));
    await user.click(screen.getByRole('button', { name: '複製' }));
    expect(copy).toHaveBeenCalledWith('2026-12-12T03:04:03.000Z WARN timer is slow');
    expect(await screen.findByText('已複製 1 行記錄')).toBeVisible();
    unmount();
  });

  it('marks where earlier lines were skipped', async () => {
    const { log: written, poll, unmount } = openTools();
    const log = await shownLog();
    written.lines.push(line(40, 'info', 'after the flood'));
    written.skips = true;
    await poll();
    expect(await within(log).findByText('after the flood')).toBeVisible();
    expect(within(log).getByText('較早的記錄已略過')).toBeVisible();
    unmount();
  });

  it('draws the newest 500 lines and the earlier ones when asked', async () => {
    const { user, unmount } = openTools('logs', numbered(620));
    const log = await shownLog('line 620');
    expect(within(log).getByText('line 121')).toBeInTheDocument();
    expect(within(log).queryByText('line 120')).toBeNull();
    await user.click(within(log).getByRole('button', { name: '顯示更早的記錄' }));
    expect(within(log).getByText('line 1')).toBeInTheDocument();
    expect(within(log).queryByRole('button', { name: '顯示更早的記錄' })).toBeNull();
    unmount();
  });

  it('counts the calls to each method, and why some were refused', async () => {
    const { user, unmount } = openTools();
    await user.click(await screen.findByRole('tab', { name: '能力' }));
    const table = await screen.findByRole('table');
    expect(textsOf(within(table).getAllByRole('columnheader'))).toEqual([
      '方法',
      '呼叫',
      '拒絕',
      '頻率限制',
    ]);
    const list = within(table).getByRole('row', { name: /accounts\.list/ });
    expect(textsOf(within(list).getAllByRole('cell'))).toEqual(['128', '2', '0']);
    expect(within(list).getByText('denied:permission')).toBeVisible();
    expect(within(list).getByText('2 次')).toBeVisible();
    const set = within(table).getByRole('row', { name: /storage\.set/ });
    expect(textsOf(within(set).getAllByRole('cell'))).toEqual(['40', '0', '3']);
    unmount();
  });

  it('shows what the plugin costs, what it may use, and how often it stopped', async () => {
    const { unmount } = openTools('resources');
    expect(await screen.findByText('3.2%')).toBeVisible();
    expect(screen.getByText('48 MB')).toBeVisible();
    expect(screen.getByText('256 MB')).toBeVisible();
    expect(screen.getByText('200 毫秒')).toBeVisible();
    expect(screen.getByText('2 次')).toBeVisible();
    expect(screen.getByText('exited with status 101')).toBeVisible();
    expect(screen.getByText('1 次')).toBeVisible();
    expect(screen.queryByText('插件沒有在執行')).toBeNull();
    unmount();
  });

  it('lists the events it was sent, newest first, without what they held', async () => {
    const { unmount } = openTools('events');
    expect(await screen.findByRole('tab', { name: '事件' })).toHaveAttribute(
      'aria-selected',
      'true',
    );
    const table = await screen.findByRole('table');
    const rows = textsOf(within(table).getAllByRole('row')).slice(1);
    expect(rows).toHaveLength(2);
    expect(rows[0]).toContain('account.usage');
    expect(rows[1]).toContain('session.message');
    unmount();
  });
});
