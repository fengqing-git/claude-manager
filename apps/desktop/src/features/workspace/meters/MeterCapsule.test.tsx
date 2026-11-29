import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { InstanceUsage, InstanceView, UsageQuery } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { MeterCapsule } from './MeterCapsule';

const GIB = 1024 ** 3;

const USAGE: InstanceUsage = {
  cpuCores: 0.48,
  cpus: 4,
  memory: 1.2 * GIB,
  memoryLimit: 4 * GIB,
  diskRead: 2_800_000,
  diskWrite: 300_000,
  diskUsed: 12 * GIB,
  diskSize: 32 * GIB,
  linux: null,
};

/** Answers `instance.usage` with `usage` and records what each call asked for. */
function stubUsage(connection: MockConnection, usage: (query: UsageQuery) => InstanceUsage) {
  const asked: UsageQuery[] = [];
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) => {
    if (method === 'instance.usage') {
      asked.push(params as UsageQuery);
      return usage(params as UsageQuery);
    }
    return call(method as never, params as never);
  }) as typeof connection.client.call;
  return asked;
}

function setup(usage: (query: UsageQuery) => InstanceUsage, view = sampleInstance('work')) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const asked = stubUsage(connection, usage);
  const rendered = renderWithProviders(<MeterCapsule view={view} />, { connection });
  return { ...rendered, asked };
}

describe('the meter capsule', () => {
  it('shows processors, memory, disk speed and network, each saying more to a screen reader', async () => {
    setup(() => USAGE);
    const meters = await screen.findByRole('toolbar', { name: '效能' });
    const cpu = await within(meters).findByRole('button', {
      name: /^CPU 12%，約 0\.48 個核心，共 4 核心/,
    });
    expect(cpu).toHaveTextContent('CPU12%');
    expect(
      within(meters).getByRole('button', { name: /^記憶體 1\.2 GB，共 4 GB/ }),
    ).toHaveTextContent('1.2GB');
    const disk = within(meters).getByRole('button', {
      name: /^硬碟讀取 2\.8 MB\/s，寫入 300 KB\/s；佔用這臺電腦 12 GB，虛擬硬碟共 32 GB/,
    });
    expect(disk).toHaveTextContent('3.1MB/s');
    expect(within(meters).getByRole('button', { name: /^網路上傳/ })).toBeVisible();
  });

  it('marks a meter close to its limit', async () => {
    setup(() => ({ ...USAGE, memory: 3.8 * GIB, diskUsed: 31 * GIB }));
    const memory = await screen.findByRole('button', { name: /^記憶體 3\.8 GB/ });
    expect(memory).toHaveAttribute('data-tone', 'warn');
    // A nearly full disk colors its space gauge, not its speed.
    const disk = screen.getByRole('button', { name: /^硬碟/ });
    expect(disk).not.toHaveAttribute('data-tone');
    expect(disk.querySelector('[data-tone="warn"]')).not.toBeNull();
    expect(screen.getByRole('button', { name: /^CPU/ })).not.toHaveAttribute('data-tone');
  });

  it('opens the details on a press and asks for Linux’s own view only while they are open', async () => {
    const { asked, user } = setup(({ linux }) => ({
      ...USAGE,
      linux: linux
        ? { cpuBusy: 0.08, memoryTotal: 4 * GIB, memoryUsed: 0.6 * GIB, memoryCached: 0.4 * GIB }
        : null,
    }));
    await user.click(await screen.findByRole('button', { name: /^CPU/ }));

    const details = await screen.findByRole('dialog', { name: '效能詳細資訊' });
    expect(asked[0]?.linux).toBe(false);
    await waitFor(() => expect(asked.at(-1)?.linux).toBe(true));
    expect(await within(details).findByText('忙碌 8.0%')).toBeVisible();
    expect(within(details).getByText('程式 614 MB · 快取 410 MB')).toBeVisible();
    expect(within(details).getByText('約 0.48 個核心 · 共 4 核心')).toBeVisible();
    expect(within(details).getByText('讀取 2.8 MB/s · 寫入 300 KB/s')).toBeVisible();
    expect(within(details).getByText('佔用這臺電腦 12 GB／虛擬硬碟共 32 GB')).toBeVisible();
  });

  it('asks for nothing while the account is not running', async () => {
    const work = sampleInstance('work');
    const stopped = {
      ...work,
      status: { ...work.status, state: { kind: 'stopped' } },
    } satisfies InstanceView;
    const { asked } = setup(() => USAGE, stopped);
    await screen.findByRole('toolbar', { name: '效能' });
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(asked).toEqual([]);
    expect(screen.getByRole('button', { name: /^CPU —/ })).toHaveTextContent('CPU—%');
  });
});
