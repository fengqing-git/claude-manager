import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { connectionWithChainedSocks5, goThrough } from '@/features/proxies/proxyTestKit';
import { createMockConnection } from '@/ipc/mock';
import type { ProxyReport } from '@/ipc/proxyChecks';
import { rememberReport } from '@/ipc/proxyChecks';
import type { UpdateInstance } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ProxyCapsule } from './ProxyCapsule';

const { open } = vi.hoisted(() => ({ open: vi.fn() }));

// Only what the capsule asks of the dialogs: the sheet itself is not this test's concern.
vi.mock('@/app/dialogs', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/app/dialogs')>()),
  useDialogs: () => ({ open }),
}));

describe('the proxy capsule', () => {
  it('closes its details when the proxy is changed, so the settings sheet is not covered', async () => {
    const { user } = renderWithProviders(<ProxyCapsule view={sampleInstance('personal')} />);

    await user.click(await screen.findByRole('button', { name: /^代理伺服器 / }));
    const details = await screen.findByRole('dialog', { name: '代理伺服器詳細資訊' });
    await user.click(within(details).getByRole('button', { name: '變更代理伺服器…' }));

    expect(open).toHaveBeenCalledWith({
      kind: 'accountSettings',
      instanceId: ids.personal,
      section: 'connection',
    });
    expect(screen.queryByRole('dialog', { name: '代理伺服器詳細資訊' })).not.toBeInTheDocument();
  });
});

/** The value beside a label in the details' list of facts. */
function factValue(details: HTMLElement, label: string): HTMLElement {
  const term = within(details).getByText(label, { selector: 'dt' });
  const value = term.nextElementSibling;
  if (!(value instanceof HTMLElement)) throw new Error(`no value for ${label}`);
  return value;
}

const losAngeles: ProxyReport = {
  state: 'healthy',
  exitIp: '198.51.100.138',
  country: 'US',
  latencyMs: 100,
  checkedAt: '2026-10-15T00:00:00Z',
  error: null,
  location: {
    country: 'United States',
    countryCode: 'US',
    region: 'California',
    city: 'Los Angeles',
    timezone: 'America/Los_Angeles',
    source: 'ipwho.is',
  },
};

it('shows estimated and corrected cities separately with the shared system environment', async () => {
  const view = structuredClone(sampleInstance('personal'));
  view.instance.environment = { timezone: 'America/Chicago', locale: 'en_US.UTF-8' };
  view.instance.proxyLocationOverride = {
    exitIp: '198.51.100.138',
    country: 'United States',
    countryCode: 'US',
    region: 'Illinois',
    city: 'Chicago',
    timezone: 'America/Chicago',
  };
  const { user, queryClient, unmount } = renderWithProviders(<ProxyCapsule view={view} />);
  await act(async () => rememberReport(queryClient, view.instance.proxyId ?? '', losAngeles));
  await user.click(await screen.findByRole('button', { name: /^代理伺服器 / }));
  const details = await screen.findByRole('dialog', { name: '代理伺服器詳細資訊' });
  // The corrected city is where the account appears to be.
  expect(factValue(details, '位置')).toHaveTextContent('美國 · 芝加哥');

  // The estimate, the correction, and the system environment are folded away until asked for.
  const region = within(details).getByRole('button', { name: '位置與時區' });
  expect(region).toHaveAttribute('aria-expanded', 'false');
  await user.click(region);
  expect(factValue(details, 'IP 推估位置')).toHaveTextContent('美國 · 洛杉磯');
  expect(factValue(details, '手動修正位置')).toHaveTextContent('美國 · 芝加哥');
  for (const label of ['時區', '系統地區', '當地時間', '系統語言'])
    expect(within(details).getAllByText(label).length).toBeGreaterThan(0);
  expect(within(details).getByText(/依 ipwho.is 推估/)).toBeVisible();
  unmount();
});

it('says which proxies come before the account’s own, only when some do', async () => {
  const connection = createMockConnection({ live: false, latency: 0 });
  const view = sampleInstance('research');
  const { user, unmount } = renderWithProviders(<ProxyCapsule view={view} />, { connection });
  await user.click(await screen.findByRole('button', { name: /^代理伺服器 / }));
  const details = await screen.findByRole('dialog', { name: '代理伺服器詳細資訊' });
  expect(within(details).queryByText('先經過')).not.toBeInTheDocument();

  await act(() => goThrough(connection, ids.tokyo, ids.osaka));
  await act(() => goThrough(connection, ids.taipei, ids.tokyo));
  await waitFor(() =>
    expect(factValue(details, '先經過')).toHaveTextContent('Osaka Home → Tokyo 1'),
  );
  unmount();
});

/** A connection, and what it was asked to change in accounts. */
function recordedUpdates() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const calls: UpdateInstance[] = [];
  const original = connection.client.call.bind(connection.client);
  connection.client.call = ((method, params) => {
    if (method === 'instance.update') calls.push(params as UpdateInstance);
    return original(method, params);
  }) as typeof connection.client.call;
  return { connection, calls };
}

it('saves a city correction for the confirmed exit', async () => {
  const view = structuredClone(sampleInstance('personal'));
  const { connection, calls } = recordedUpdates();
  const { user, queryClient, unmount } = renderWithProviders(<ProxyCapsule view={view} />, {
    connection,
  });
  await act(async () => rememberReport(queryClient, view.instance.proxyId ?? '', losAngeles));
  await user.click(await screen.findByRole('button', { name: /^代理伺服器 / }));
  const details = await screen.findByRole('dialog', { name: '代理伺服器詳細資訊' });
  await user.click(within(details).getByRole('button', { name: '位置與時區' }));
  await user.click(within(details).getByRole('button', { name: '修正城市…' }));
  const city = within(details).getByRole('textbox', { name: '城市' });
  await user.clear(city);
  await user.type(city, 'Chicago');
  expect(calls).toEqual([]);
  await user.click(within(details).getByRole('button', { name: '儲存' }));
  await waitFor(() => expect(calls).toHaveLength(1));
  expect(calls[0]?.patch.proxyLocationOverride).toMatchObject({
    kind: 'set',
    value: { exitIp: '198.51.100.138', countryCode: 'US', city: 'Chicago' },
  });
  unmount();
});

it('shows and changes a correction of the address other sites see, and leaves it with that', async () => {
  const view = structuredClone(sampleInstance('personal'));
  const others = '198.51.100.139';
  view.instance.proxyLocationOverride = {
    exitIp: others,
    country: 'United States',
    countryCode: 'US',
    region: 'Illinois',
    city: 'Chicago',
    timezone: 'America/Chicago',
  };
  const { connection, calls } = recordedUpdates();
  const { user, queryClient, unmount } = renderWithProviders(<ProxyCapsule view={view} />, {
    connection,
  });
  const report = { ...losAngeles, othersIp: others };
  await act(async () => rememberReport(queryClient, view.instance.proxyId ?? '', report));
  await user.click(await screen.findByRole('button', { name: /^代理伺服器 / }));
  const details = await screen.findByRole('dialog', { name: '代理伺服器詳細資訊' });
  await user.click(within(details).getByRole('button', { name: '位置與時區' }));
  expect(factValue(details, '手動修正位置')).toHaveTextContent('美國 · 芝加哥');

  await user.click(within(details).getByRole('button', { name: '修正城市…' }));
  const city = within(details).getByRole('textbox', { name: '城市' });
  expect(city).toHaveValue('Chicago');
  await user.clear(city);
  await user.type(city, 'Springfield');
  await user.click(within(details).getByRole('button', { name: '儲存' }));
  await waitFor(() => expect(calls).toHaveLength(1));
  expect(calls[0]?.patch.proxyLocationOverride).toMatchObject({
    kind: 'set',
    value: { exitIp: others, city: 'Springfield' },
  });
  unmount();
});

describe('what the capsule itself shows', () => {
  it('is the name and latency, never an address or a place', async () => {
    const view = structuredClone(sampleInstance('personal'));
    const { queryClient, unmount } = renderWithProviders(<ProxyCapsule view={view} />);
    await act(async () => rememberReport(queryClient, view.instance.proxyId ?? '', losAngeles));
    const capsule = await screen.findByRole('button', { name: /^代理伺服器 / });
    await waitFor(() => expect(capsule).toHaveTextContent('100 ms'));
    expect(capsule.textContent).not.toMatch(/\d+\.\d+\.\d+\.\d+/);
    expect(capsule).not.toHaveTextContent('美國');
    expect(capsule).not.toHaveAccessibleName(/216\.36/);
    unmount();
  });

  it('shows just the name before anything is measured, and for a stopped account', async () => {
    const view = structuredClone(sampleInstance('personal'));
    view.status.proxyHealth = 'unknown';
    const { unmount } = renderWithProviders(<ProxyCapsule view={view} />);
    const capsule = await screen.findByRole('button', { name: /^代理伺服器 / });
    expect(capsule.textContent).not.toMatch(/\d+\.\d+/);
    expect(capsule.textContent).not.toMatch(/:\d+/);
    unmount();
  });

  it('keeps the addresses in the details', async () => {
    const view = structuredClone(sampleInstance('personal'));
    const { user, queryClient, unmount } = renderWithProviders(<ProxyCapsule view={view} />);
    await act(async () => rememberReport(queryClient, view.instance.proxyId ?? '', losAngeles));
    await user.click(await screen.findByRole('button', { name: /^代理伺服器 / }));
    const details = await screen.findByRole('dialog', { name: '代理伺服器詳細資訊' });
    expect(factValue(details, '對外 IP')).toHaveTextContent('198.51.100.138');
    unmount();
  });

  it('says in the details that a SOCKS5 server is reached through a front node', async () => {
    const { connection, proxy } = await connectionWithChainedSocks5();
    const view = structuredClone(sampleInstance('personal'));
    view.instance.proxyId = proxy.id;
    const { user, unmount } = renderWithProviders(<ProxyCapsule view={view} />, { connection });
    await user.click(await screen.findByRole('button', { name: /^代理伺服器 / }));
    const details = await screen.findByRole('dialog', { name: '代理伺服器詳細資訊' });
    expect(factValue(details, '通訊協定')).toHaveTextContent('SOCKS5 · 經前置節點');
    unmount();
  });

  it('says what is wrong when the proxy is failing', async () => {
    const view = structuredClone(sampleInstance('personal'));
    view.status.proxyHealth = 'down';
    const { unmount } = renderWithProviders(<ProxyCapsule view={view} />);
    const capsule = await screen.findByRole('button', { name: /^代理伺服器 / });
    expect(capsule.textContent?.length).toBeGreaterThan(view.instance.name.length);
    expect(capsule).not.toHaveTextContent(/\d+ ms/);
    unmount();
  });
});
