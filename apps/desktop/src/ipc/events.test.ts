import { isCancelledError, QueryClient } from '@tanstack/react-query';
import { describe, expect, it } from 'vitest';
import { ids, sampleSnapshot } from '@/test/fixtures';
import { applyChromeWant, applyEvent, type DeliveryMap, type ProgressMap } from './events';
import type { ProxyReport, ProxyReports } from './proxyChecks';
import { queryKeys } from './queryKeys';
import type {
  ComponentInfo,
  DaemonEvent,
  InstanceView,
  LoginRequest,
  ProxyServer,
  SessionInfo,
  SshServer,
} from './types';

function setup() {
  const client = new QueryClient();
  const snapshot = sampleSnapshot();
  applyEvent(client, { event: 'snapshot', data: snapshot });
  const instances = () => client.getQueryData<InstanceView[]>(queryKeys.instances) ?? [];
  return { client, snapshot, instances };
}

describe('applyEvent', () => {
  it('takes an account’s new list of models as it comes, for the engine it is of', () => {
    const { client, snapshot } = setup();
    const list = (label: string, engine: 'cli' | 'desktop') => ({
      instance: ids.work,
      engine,
      models: [{ id: 'opus', label }],
    });
    applyEvent(client, { event: 'claude.modelsChanged', data: list('Opus 5.6', 'cli') });
    applyEvent(client, { event: 'claude.modelsChanged', data: list('Opus 5.5', 'desktop') });
    applyEvent(client, { event: 'claude.modelsChanged', data: list('Opus 6', 'cli') });
    const read = (engine: 'cli' | 'desktop') =>
      client.getQueryData(queryKeys.claudeModels(ids.work, engine));
    expect(read('cli')).toEqual(list('Opus 6', 'cli'));
    expect(read('desktop')).toEqual(list('Opus 5.5', 'desktop'));
    // One that changed while disconnected is read again; an account that is gone has none.
    applyEvent(client, { event: 'snapshot', data: snapshot });
    const key = queryKeys.claudeModels(ids.work, 'cli');
    expect(client.getQueryState(key)?.isInvalidated).toBe(true);
    applyEvent(client, { event: 'instance.removed', data: { id: ids.work } });
    expect(client.getQueryState(key)).toBeUndefined();
  });

  it.each(['status', 'snapshot'] as const)(
    'does not let an older pending instance list replace a newer %s event',
    async (kind) => {
      const { client, snapshot, instances } = setup();
      let resolve = (_views: InstanceView[]) => {};
      const older = snapshot.instances.map((view) => ({
        ...view,
        status: { ...view.status, state: { kind: 'stopped' as const } },
      }));
      const pending = client
        .fetchQuery({
          queryKey: queryKeys.instances,
          queryFn: () =>
            new Promise<InstanceView[]>((done) => {
              resolve = done;
            }),
        })
        .catch((error: unknown) => error);
      const first = snapshot.instances[0];
      if (!first) throw new Error('fixture');
      const status = { ...first.status, state: { kind: 'running' as const } };
      if (kind === 'status') {
        applyEvent(client, {
          event: 'instance.status',
          data: { instance: first.instance.id, status },
        });
      } else {
        applyEvent(client, {
          event: 'snapshot',
          data: {
            ...snapshot,
            instances: snapshot.instances.map((view) =>
              view.instance.id === first.instance.id ? { ...view, status } : view,
            ),
          },
        });
      }
      resolve(older);
      expect(isCancelledError(await pending)).toBe(true);
      expect(
        instances().find((view) => view.instance.id === first.instance.id)?.status.state.kind,
      ).toBe('running');
      expect(client.getQueryState(queryKeys.instances)?.fetchStatus).toBe('idle');
      client.clear();
    },
  );

  it('does not cancel an initial list for a status that cannot yet be applied', async () => {
    const client = new QueryClient();
    const snapshot = sampleSnapshot();
    const view = snapshot.instances[0];
    if (!view) throw new Error('fixture');
    let resolve = (_views: InstanceView[]) => {};
    const pending = client.fetchQuery({
      queryKey: queryKeys.instances,
      queryFn: () =>
        new Promise<InstanceView[]>((done) => {
          resolve = done;
        }),
    });
    applyEvent(client, {
      event: 'instance.status',
      data: { instance: view.instance.id, status: view.status },
    });
    resolve(snapshot.instances);
    await expect(pending).resolves.toEqual(snapshot.instances);
    expect(client.getQueryData(queryKeys.instances)).toEqual(snapshot.instances);
    client.clear();
  });

  it('replaces everything with a snapshot', () => {
    const { client, snapshot, instances } = setup();
    expect(instances().map((view) => view.instance.name)).toEqual([
      'Work',
      'Personal',
      'Client A',
      'Research',
    ]);
    expect(client.getQueryData(queryKeys.proxies)).toEqual(snapshot.proxies);
    expect(client.getQueryData(queryKeys.preferences)).toEqual(snapshot.preferences);
  });

  it('offers to open Chrome only for what programs in Linux asked for', () => {
    const client = new QueryClient();
    const offers = () => client.getQueryData(queryKeys.chromeOffers);
    applyEvent(client, {
      event: 'snapshot',
      data: {
        ...sampleSnapshot(),
        desktopWanted: [
          { instance: ids.work, app: 'chrome', fromGuest: true },
          { instance: ids.personal, app: 'chrome' },
          { instance: ids.clientA, app: 'claude', fromGuest: true },
        ],
      },
    });
    expect(offers()).toEqual([ids.work]);
    const linux = { instance: ids.research, app: 'chrome', fromGuest: true } as const;
    applyEvent(client, { event: 'desktop.wanted', data: linux });
    applyEvent(client, { event: 'desktop.wanted', data: linux });
    expect(offers()).toEqual([ids.work, ids.research]);
    // The person asked for Work's Chrome: the shell opens it, so there is nothing to offer.
    applyEvent(client, { event: 'desktop.wanted', data: { instance: ids.work, app: 'chrome' } });
    expect(offers()).toEqual([ids.research]);
    applyEvent(client, { event: 'instance.removed', data: { id: ids.research } });
    expect(offers()).toEqual([]);
    expect(applyChromeWant(undefined, { instance: ids.work, app: 'claude' })).toEqual([]);
  });

  it('keeps one question an account about a sign-in to Claude Desktop, until it is over', () => {
    const client = new QueryClient();
    const offers = () => client.getQueryData(queryKeys.engineOffers);
    const unnamed = { instance: ids.personal, engine: 'cli' } as const;
    const named = { ...unnamed, engine: 'desktop', email: 'studio@example.com' } as const;
    const other = { ...named, instance: ids.work } as const;
    applyEvent(client, {
      event: 'snapshot',
      data: { ...sampleSnapshot(), engineOffers: [unnamed] },
    });
    applyEvent(client, { event: 'engine.offer', data: { instance: ids.work, offer: other } });
    expect(offers()).toEqual([unnamed, other]);
    // Named where it stands, so it keeps its turn.
    applyEvent(client, { event: 'engine.offer', data: { instance: ids.personal, offer: named } });
    expect(offers()).toEqual([named, other]);
    applyEvent(client, { event: 'engine.offer', data: { instance: ids.personal } });
    expect(offers()).toEqual([other]);
    applyEvent(client, { event: 'instance.removed', data: { id: ids.work } });
    expect(offers()).toEqual([]);
    applyEvent(client, { event: 'engine.offer', data: { instance: ids.work, offer: other } });
    applyEvent(client, { event: 'snapshot', data: sampleSnapshot() });
    expect(offers()).toEqual([]);
  });

  it('upserts changed accounts and keeps them in display order', () => {
    const { client, snapshot, instances } = setup();
    const [first] = snapshot.instances;
    if (!first) throw new Error('fixture');
    const moved = { ...first, instance: { ...first.instance, name: 'Work 2', sortOrder: 99 } };
    applyEvent(client, { event: 'instance.changed', data: moved });
    expect(instances().map((view) => view.instance.name)).toEqual([
      'Personal',
      'Client A',
      'Research',
      'Work 2',
    ]);
  });

  it('is idempotent, so repeated events change nothing', () => {
    const { client, snapshot, instances } = setup();
    const view = snapshot.instances[1];
    if (!view) throw new Error('fixture');
    const event: DaemonEvent = { event: 'instance.changed', data: view };
    applyEvent(client, event);
    const once = instances();
    applyEvent(client, event);
    expect(instances()).toEqual(once);
  });

  it('applies status changes and clears boot progress once starting ends', () => {
    const { client, instances } = setup();
    applyEvent(client, {
      event: 'instance.progress',
      data: { instance: ids.clientA, phase: 'firstTimeSetup', percent: 40 },
    });
    expect(client.getQueryData<ProgressMap>(queryKeys.progress)?.[ids.clientA]?.percent).toBe(40);

    const status = {
      state: { kind: 'running' as const },
      since: '2026-10-14T10:05:00Z',
      sessions: 0,
      pendingRestart: false,
      signedInAs: null,
      lastError: null,
    };
    applyEvent(client, { event: 'instance.status', data: { instance: ids.clientA, status } });
    expect(instances().find((view) => view.instance.id === ids.clientA)?.status).toEqual(status);
    expect(client.getQueryData<ProgressMap>(queryKeys.progress)?.[ids.clientA]).toBeUndefined();
  });

  it('ignores status for an account it does not know yet', () => {
    const { client, instances } = setup();
    const before = instances();
    applyEvent(client, {
      event: 'instance.status',
      data: {
        instance: 'unknown',
        status: {
          state: { kind: 'stopped' },
          since: '2026-10-14T10:00:00Z',
          sessions: 0,
          pendingRestart: false,
          signedInAs: null,
          lastError: null,
        },
      },
    });
    expect(instances()).toBe(before);
  });

  it('removes accounts and their sessions', () => {
    const { client, instances } = setup();
    const session: SessionInfo = {
      id: 's1',
      instance: ids.work,
      kind: 'claude',
      client: 'gui',
      cwd: '/Users/me/Developer/app',
      origin: 'Claude Manager',
      startedAt: '2026-10-14T10:00:00Z',
    };
    applyEvent(client, { event: 'session.opened', data: session });
    expect(client.getQueryData<SessionInfo[]>(queryKeys.sessions(ids.work))).toEqual([session]);
    applyEvent(client, { event: 'instance.removed', data: { id: ids.work } });
    expect(instances().some((view) => view.instance.id === ids.work)).toBe(false);
    expect(client.getQueryData(queryKeys.sessions(ids.work))).toBeUndefined();
  });

  it('tracks sessions opening and closing', () => {
    const { client } = setup();
    const session: SessionInfo = {
      id: 's2',
      instance: ids.personal,
      kind: 'shell',
      client: 'cli',
      cwd: '/Users/me/Documents/notes',
      origin: 'ttys009',
      startedAt: '2026-10-14T10:00:00Z',
    };
    applyEvent(client, { event: 'session.opened', data: session });
    applyEvent(client, { event: 'session.opened', data: session });
    expect(client.getQueryData<SessionInfo[]>(queryKeys.sessions(ids.personal))).toHaveLength(1);
    applyEvent(client, {
      event: 'session.closed',
      data: { instance: ids.personal, session: 's2' },
    });
    expect(client.getQueryData<SessionInfo[]>(queryKeys.sessions(ids.personal))).toEqual([]);
  });

  it('records how the connections of an account through its proxy go', () => {
    const { client, instances } = setup();
    applyEvent(client, {
      event: 'proxy.health',
      data: { instance: ids.work, proxy: ids.tokyo, health: 'down' },
    });
    const work = instances().find((view) => view.instance.id === ids.work);
    expect(work?.status.proxyHealth).toBe('down');
    expect(work?.status.state.kind).toBe('running');
    const before = instances();
    applyEvent(client, {
      event: 'proxy.health',
      data: { instance: 'gone', proxy: null, health: 'healthy' },
    });
    expect(instances()).toBe(before);
  });

  it('forgets what a check found once the proxy changes or is removed', () => {
    const { client, snapshot } = setup();
    const report: ProxyReport = {
      state: 'healthy',
      exitIp: '192.0.2.140',
      country: 'KR',
      latencyMs: 40,
      checkedAt: '2026-10-14T10:00:00Z',
      error: null,
    };
    const reports = () => client.getQueryData<ProxyReports>(queryKeys.proxyReports) ?? {};
    const seoul = snapshot.proxies.find((proxy) => proxy.id === ids.seoul);
    if (!seoul) throw new Error('fixture');

    client.setQueryData<ProxyReports>(queryKeys.proxyReports, { [ids.seoul]: report });
    applyEvent(client, { event: 'proxy.changed', data: seoul });
    expect(reports()[ids.seoul]).toEqual(report);
    applyEvent(client, {
      event: 'proxy.changed',
      data: { ...seoul, port: 1081, updatedAt: '2026-10-14T10:05:00Z' },
    });
    expect(reports()[ids.seoul]).toBeUndefined();

    client.setQueryData<ProxyReports>(queryKeys.proxyReports, { [ids.seoul]: report });
    applyEvent(client, { event: 'proxy.removed', data: { id: ids.seoul } });
    const proxies = client.getQueryData<ProxyServer[]>(queryKeys.proxies) ?? [];
    expect(proxies.some((proxy) => proxy.id === ids.seoul)).toBe(false);
    expect(reports()[ids.seoul]).toBeUndefined();
  });

  it('forgets what checks through a changed proxy found, at whatever distance', () => {
    const { client, snapshot } = setup();
    // Taipei goes through Tokyo, which goes through Seoul.
    const fronts = new Map<string, string>([
      [ids.taipei, ids.tokyo],
      [ids.tokyo, ids.seoul],
    ]);
    const proxies = snapshot.proxies.map((proxy) => ({
      ...proxy,
      frontId: fronts.get(proxy.id) ?? null,
    }));
    const tokyo = proxies.find((proxy) => proxy.id === ids.tokyo);
    const seoul = proxies.find((proxy) => proxy.id === ids.seoul);
    if (!tokyo || !seoul) throw new Error('fixture');
    applyEvent(client, { event: 'snapshot', data: { ...snapshot, proxies } });

    const report: ProxyReport = {
      state: 'healthy',
      exitIp: '192.0.2.88',
      country: 'TW',
      latencyMs: 40,
      checkedAt: '2026-10-14T10:00:00Z',
      error: null,
    };
    const checked = [ids.singapore, ids.seoul, ids.tokyo, ids.taipei];
    const keptAfter = (data: ProxyServer) => {
      const reports = Object.fromEntries(checked.map((id) => [id, report]));
      client.setQueryData<ProxyReports>(queryKeys.proxyReports, reports);
      applyEvent(client, { event: 'proxy.changed', data });
      return Object.keys(client.getQueryData<ProxyReports>(queryKeys.proxyReports) ?? {});
    };
    expect(keptAfter({ ...seoul, port: 1081 })).toEqual([ids.singapore]);
    expect(keptAfter({ ...tokyo, frontId: null })).toEqual([ids.singapore, ids.seoul]);
  });

  it('keeps components and pending sign-ins current', () => {
    const { client, snapshot } = setup();
    const components = () => client.getQueryData<ComponentInfo[]>(queryKeys.components);
    const logins = () => client.getQueryData<LoginRequest[]>(queryKeys.logins);
    expect(components()).toEqual(snapshot.components);
    applyEvent(client, {
      event: 'component.changed',
      data: {
        id: 'linux',
        state: { kind: 'downloading', percent: 40, receivedMib: 420, totalMib: 1049 },
        version: null,
        sizeMib: null,
      },
    });
    expect(components()).toHaveLength(snapshot.components.length);
    expect(components()?.find((component) => component.id === 'linux')?.state.kind).toBe(
      'downloading',
    );

    expect(logins()).toEqual([]);
    const login: LoginRequest = {
      requestId: 'r1',
      instance: ids.work,
      url: 'https://claude.ai/oauth/authorize',
      createdAt: '2026-10-14T10:00:00Z',
    };
    applyEvent(client, { event: 'login.requested', data: login });
    applyEvent(client, { event: 'login.requested', data: login });
    expect(logins()).toEqual([login]);
    applyEvent(client, {
      event: 'login.finished',
      data: { requestId: 'r1', instance: ids.work, outcome: 'dismissed' },
    });
    expect(logins()).toEqual([]);
  });

  it('replaces the SSH servers with the list an event carries, and reads it again after a snapshot', async () => {
    const { client, snapshot } = setup();
    const server: SshServer = {
      id: 'ssh-1',
      name: 'prod-web',
      host: 'web.example.com',
      port: 22,
      user: 'deploy',
      auth: { kind: 'password' },
      route: { kind: 'direct' },
      hostKey: null,
      note: '',
      accounts: [],
      createdAt: '2026-11-16T00:00:00Z',
      updatedAt: '2026-11-16T00:00:00Z',
    };
    client.setQueryData(queryKeys.sshServers, []);
    applyEvent(client, { event: 'sshServer.changed', data: [server] });
    expect(client.getQueryData(queryKeys.sshServers)).toEqual([server]);
    applyEvent(client, { event: 'sshServer.changed', data: [] });
    expect(client.getQueryData(queryKeys.sshServers)).toEqual([]);

    applyEvent(client, { event: 'snapshot', data: snapshot });
    expect(client.getQueryState(queryKeys.sshServers)?.isInvalidated).toBe(true);
  });

  it('upserts folders and preferences', () => {
    const { client, snapshot } = setup();
    const folder = snapshot.folders[0];
    if (!folder) throw new Error('fixture');
    applyEvent(client, { event: 'folder.changed', data: { ...folder, instances: [] } });
    const folders = client.getQueryData<typeof snapshot.folders>(queryKeys.folders) ?? [];
    expect(folders.find((candidate) => candidate.id === folder.id)?.instances).toEqual([]);
    expect(folders).toHaveLength(snapshot.folders.length);

    applyEvent(client, {
      event: 'prefs.changed',
      data: { ...snapshot.preferences, idleStopMinutes: 5 },
    });
    expect(
      client.getQueryData<typeof snapshot.preferences>(queryKeys.preferences)?.idleStopMinutes,
    ).toBe(5);
  });

  it('keeps the latest traffic per running account, and forgets it when the account stops', () => {
    const { client, snapshot } = setup();
    const sample = {
      instance: ids.work,
      up: 2_100,
      down: 48_000,
      sent: 12_300_000,
      received: 340_000_000,
    };
    applyEvent(client, { event: 'instance.traffic', data: sample });
    expect(client.getQueryData(queryKeys.traffic(ids.work))).toMatchObject({ sample, quietFor: 0 });
    // Only that account's entry changes.
    expect(client.getQueryData(queryKeys.traffic(ids.personal))).toBeUndefined();

    const work = snapshot.instances.find((view) => view.instance.id === ids.work);
    if (!work) throw new Error('fixture');
    const stopped = { ...work.status, state: { kind: 'stopped' as const } };
    applyEvent(client, { event: 'instance.status', data: { instance: ids.work, status: stopped } });
    expect(client.getQueryData(queryKeys.traffic(ids.work))).toBeNull();

    // The closing zero sample after the stop leaves nothing behind.
    applyEvent(client, { event: 'instance.traffic', data: { ...sample, up: 0, down: 0 } });
    expect(client.getQueryData(queryKeys.traffic(ids.work))).toBeNull();
  });

  it('starts traffic over with a snapshot', () => {
    const { client, snapshot } = setup();
    const sample = { instance: ids.personal, up: 0, down: 0, sent: 1, received: 2 };
    applyEvent(client, { event: 'instance.traffic', data: sample });
    expect(client.getQueryData(queryKeys.traffic(ids.personal))).not.toBeNull();
    applyEvent(client, { event: 'snapshot', data: snapshot });
    expect(client.getQueryData(queryKeys.traffic(ids.personal))).toBeNull();
  });

  it('keeps deliveries under way in their order, and lets finished ones go', () => {
    const { client, snapshot } = setup();
    const deliveries = () =>
      Object.values(client.getQueryData<DeliveryMap>(queryKeys.deliveries) ?? {});
    const first = { id: 'a', fileName: 'A.cmaccount' };
    const second = { id: 'b', fileName: 'B.cmaccount' };
    applyEvent(client, {
      event: 'delivery.changed',
      data: { ...first, state: 'downloading', percent: 5 },
    });
    applyEvent(client, {
      event: 'delivery.changed',
      data: { ...second, state: 'downloading', percent: 1 },
    });
    applyEvent(client, { event: 'delivery.changed', data: { ...first, state: 'importing' } });
    expect(deliveries().map((update) => [update.id, update.state])).toEqual([
      ['a', 'importing'],
      ['b', 'downloading'],
    ]);

    applyEvent(client, {
      event: 'delivery.changed',
      data: { ...first, state: 'imported', instance: ids.work, accountName: 'Work' },
    });
    applyEvent(client, {
      event: 'delivery.changed',
      data: { ...second, state: 'failed', error: { code: 'internal', message: 'x' } },
    });
    expect(deliveries()).toEqual([]);

    // One that ended while disconnected must not linger; one still going reports again.
    applyEvent(client, {
      event: 'delivery.changed',
      data: { ...first, state: 'downloading', percent: 9 },
    });
    applyEvent(client, { event: 'snapshot', data: snapshot });
    expect(deliveries()).toEqual([]);
  });
});
