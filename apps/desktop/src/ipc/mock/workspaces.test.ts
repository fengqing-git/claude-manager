import { afterEach, describe, expect, it } from 'vitest';
import type { DaemonEvent } from '../types';
import { HOME, ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';
import { folderName } from './workspaces';

let connection: MockConnection | null = null;

afterEach(() => {
  connection?.dispose();
  connection = null;
});

function setup() {
  connection = createMockConnection({ live: false, latency: 0 });
  const events: DaemonEvent[] = [];
  connection.client.subscribe((event) => events.push(event));
  return { client: connection.client, events };
}

describe('mock account folders on this computer', () => {
  it('makes the folder under the home folder, shared with the account alone', async () => {
    const { client, events } = setup();
    const folder = await client.call('folder.workspace', { instance: ids.personal });
    expect(folder.path).toBe(`${HOME}/Claude Manager/Personal`);
    expect(folder.instances).toEqual([ids.personal]);
    expect(folder.readOnly).toEqual([]);
    expect(folder.workspaceOf).toBe(ids.personal);
    expect(events).toContainEqual({ event: 'folder.changed', data: folder });
    const listed = await client.call('folder.list', null);
    expect(listed.filter((other) => other.workspaceOf === ids.personal)).toEqual([folder]);
  });

  it('answers with the same folder again and announces nothing', async () => {
    const { client, events } = setup();
    const first = await client.call('folder.workspace', { instance: ids.personal });
    const count = events.length;
    expect(await client.call('folder.workspace', { instance: 'claude2' })).toEqual(first);
    expect(events).toHaveLength(count);
  });

  it('keeps the folder when the account is renamed or stops sharing it', async () => {
    const { client } = setup();
    const first = await client.call('folder.workspace', { instance: ids.personal });
    await client.call('instance.update', { id: ids.personal, patch: { name: 'Home' } });
    await client.call('folder.remove', { id: first.id });
    const again = await client.call('folder.workspace', { instance: ids.personal });
    expect(again.path).toBe(first.path);
  });

  it('numbers a name in use and forgets a deleted account', async () => {
    const { client } = setup();
    const first = await client.call('folder.workspace', { instance: ids.work });
    await client.call('instance.delete', { id: ids.work, confirm: 'claude1', deleteProxy: false });
    const left = (await client.call('folder.list', null)).find((folder) => folder.id === first.id);
    expect(left?.workspaceOf).toBeUndefined();

    const created = await client.call('instance.create', { name: 'Work' });
    const second = await client.call('folder.workspace', { instance: created.instance.id });
    expect(second.path).toBe(`${HOME}/Claude Manager/Work 2`);
  });

  it('refuses a folder inside a shared one and changes nothing', async () => {
    const { client } = setup();
    await client.call('folder.add', { path: `${HOME}/Claude Manager`, instances: [ids.work] });
    const before = await client.call('folder.list', null);
    await expect(client.call('folder.workspace', { instance: ids.personal })).rejects.toMatchObject(
      {
        apiError: {
          code: 'workspace_overlaps_shared',
          params: { folder: `${HOME}/Claude Manager`, account: 'claude2' },
        },
      },
    );
    expect(await client.call('folder.list', null)).toEqual(before);
  });

  it('makes names both systems accept', () => {
    expect(folderName('a/b: c.', 'claude1')).toBe('a_b_ c');
    expect(folderName('..', 'claude3')).toBe('claude3');
    expect(folderName('CON', 'claude1')).toBe('_CON');
    expect(folderName('個人帳號', 'claude1')).toBe('個人帳號');
  });
});
