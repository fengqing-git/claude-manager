import { afterEach, describe, expect, it } from 'vitest';
import { HOME, ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';

let connection: MockConnection | null = null;

afterEach(() => {
  connection?.dispose();
  connection = null;
});

async function setup() {
  connection = createMockConnection({ live: false, latency: 0 });
  const { client } = connection;
  const papers = (await client.call('folder.list', null)).find((folder) =>
    folder.path.endsWith('/papers'),
  );
  if (!papers) throw new Error('no papers folder');
  const readOnlyOf = async () =>
    (await client.call('folder.list', null)).find((folder) => folder.id === papers.id)?.readOnly;
  return { client, papers, readOnlyOf };
}

describe('mock shared folder access', () => {
  it('lets every account a new folder is shared with change it', async () => {
    const { client } = await setup();
    const folder = await client.call('folder.add', {
      path: `${HOME}/Projects/site`,
      instances: [ids.personal, ids.work],
    });
    expect(folder.instances).toEqual([ids.personal, ids.work]);
    expect(folder.readOnly).toEqual([]);
  });

  it('keeps the mode of accounts that keep access, and lets added ones change it', async () => {
    const { client, papers } = await setup();
    expect(papers.readOnly).toEqual([ids.work]);

    const added = await client.call('folder.add', { path: papers.path, instances: [ids.personal] });
    expect(added.instances).toEqual([ids.research, ids.work, ids.personal]);
    expect(added.readOnly).toEqual([ids.work]);

    const kept = await client.call('folder.setAccess', {
      id: papers.id,
      instances: [ids.work, ids.clientA],
    });
    expect(kept.readOnly).toEqual([ids.work]);

    // An account that loses access starts over: shared again, it may change the folder.
    await client.call('folder.setAccess', { id: papers.id, instances: [ids.clientA] });
    const again = await client.call('folder.setAccess', {
      id: papers.id,
      instances: [ids.clientA, ids.work],
    });
    expect(again.readOnly).toEqual([]);
  });

  it('switches one account between changing and only reading', async () => {
    const { client, papers } = await setup();
    const reading = await client.call('folder.setReadOnly', {
      id: papers.id,
      instance: ids.research,
      readOnly: true,
    });
    expect(reading.readOnly).toEqual([ids.research, ids.work]);
    const writing = await client.call('folder.setReadOnly', {
      id: papers.id,
      instance: ids.work,
      readOnly: false,
    });
    expect(writing.readOnly).toEqual([ids.research]);
  });

  it('refuses an account that does not see the folder', async () => {
    const { client, papers, readOnlyOf } = await setup();
    await expect(
      client.call('folder.setReadOnly', { id: papers.id, instance: ids.personal, readOnly: true }),
    ).rejects.toMatchObject({ apiError: { code: 'folder_not_shared' } });
    expect(await readOnlyOf()).toEqual([ids.work]);
  });

  it('shares any folder outside Claude Manager’s own and Linux’s own', async () => {
    const { client } = await setup();
    for (const path of [
      `${HOME}/.ssh`,
      `${HOME}/Library/Mobile Documents`,
      '/Applications',
      '/opt/homebrew',
      '/private/tmp',
      '/Volumes/Work',
    ]) {
      const folder = await client.call('folder.add', { path, instances: [ids.personal] });
      expect(folder.path).toBe(path);
    }
    const home = await client.call('folder.add', {
      path: HOME,
      instances: [ids.personal],
      replace: true,
    });
    expect(home.path).toBe(HOME);
  });

  it('refuses Claude Manager’s own folders and anything inside them', async () => {
    const { client } = await setup();
    for (const path of [
      `${HOME}/Library/Application Support/dev.zoe.claude-manager.dev`,
      `${HOME}/library/logs/dev.zoe.claude-manager.dev/daemon`,
      `${HOME}/.local/bin`,
    ]) {
      await expect(
        client.call('folder.add', { path, instances: [ids.personal] }),
      ).rejects.toMatchObject({ apiError: { code: 'folder_forbidden', params: { path } } });
      const check = await client.call('folder.check', { path, instance: ids.personal });
      expect(check.suggestion).toBeNull();
    }
  });

  it('refuses a folder that would cover Linux’s own', async () => {
    const { client } = await setup();
    const cases: [string, string][] = [
      ['/', '/'],
      ['/usr/local/src', '/usr'],
      ['/mnt', '/mnt/cm'],
      ['/dev', '/dev'],
    ];
    for (const [path, linuxPath] of cases) {
      await expect(
        client.call('folder.add', { path, instances: [ids.personal] }),
      ).rejects.toMatchObject({
        apiError: { code: 'folder_replaces_linux', params: { path, linux_path: linuxPath } },
      });
    }
  });

  it('forgets a deleted account in the folders it saw', async () => {
    const { client, papers, readOnlyOf } = await setup();
    await client.call('instance.delete', { id: ids.work, confirm: 'claude1', deleteProxy: false });
    expect(await readOnlyOf()).toEqual([]);
    const folders = await client.call('folder.list', null);
    expect(folders.find((folder) => folder.id === papers.id)?.instances).toEqual([ids.research]);
  });
});
