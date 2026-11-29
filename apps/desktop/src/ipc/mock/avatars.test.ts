import { afterEach, describe, expect, it } from 'vitest';
import type { DaemonEvent } from '../types';
import { ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';

let connection: MockConnection | null = null;

afterEach(() => {
  connection?.dispose();
  connection = null;
});

/** The first bytes of a PNG file, which is all the mock looks at where nothing can draw. */
const PNG = btoa(String.fromCharCode(0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13));

function setup() {
  connection = createMockConnection({ live: false, latency: 0 });
  const events: DaemonEvent[] = [];
  connection.client.subscribe((event) => events.push(event));
  const changed = () =>
    events.flatMap((event) => (event.event === 'instance.changed' ? [event.data.instance] : []));
  return { client: connection.client, changed };
}

describe('mock account pictures', () => {
  it('starts with pictures for Personal and Research only', async () => {
    const { client } = setup();
    const views = await client.call('instance.list', null);
    const avatars = Object.fromEntries(
      views.map((view) => [view.instance.id, view.instance.avatar]),
    );
    expect(avatars[ids.work]).toBeNull();
    expect(avatars[ids.personal]).toMatch(/^[0-9a-f]{16}$/);
    expect(avatars[ids.research]).toMatch(/^[0-9a-f]{16}$/);

    const personal = await client.call('instance.avatar', { instance: ids.personal });
    expect(personal?.version).toBe(avatars[ids.personal]);
    expect(personal?.dataUrl).toMatch(/^data:image\//);
    expect(await client.call('instance.avatar', { instance: 'claude1' })).toBeNull();
  });

  it('keeps a new picture under a new version and tells every window', async () => {
    const { client, changed } = setup();
    const view = await client.call('instance.setAvatar', {
      instance: ids.work,
      image: PNG,
      crop: { x: 0, y: 0, size: 1 },
    });
    const version = view.instance.avatar;
    expect(version).toMatch(/^[0-9a-f]{16}$/);
    expect(changed().at(-1)?.avatar).toBe(version);
    const picture = await client.call('instance.avatar', { instance: ids.work });
    expect(picture).toEqual({ version, dataUrl: `data:image/png;base64,${PNG}` });

    const cleared = await client.call('instance.clearAvatar', { instance: ids.work });
    expect(cleared.instance.avatar).toBeNull();
    expect(changed().at(-1)?.avatar).toBeNull();
    expect(await client.call('instance.avatar', { instance: ids.work })).toBeNull();
  });

  it('refuses what is not a PNG, JPEG, WebP or GIF file, or is too large', async () => {
    const { client, changed } = setup();
    const refused = { apiError: { code: 'avatar_invalid' } };
    await expect(
      client.call('instance.setAvatar', { instance: ids.work, image: btoa('just some text') }),
    ).rejects.toMatchObject(refused);
    await expect(
      client.call('instance.setAvatar', { instance: ids.work, image: 'not base64!' }),
    ).rejects.toMatchObject(refused);
    const huge = btoa(String.fromCharCode(0x89, 0x50) + 'x'.repeat(10 * 1024 * 1024));
    await expect(
      client.call('instance.setAvatar', { instance: ids.work, image: huge }),
    ).rejects.toMatchObject(refused);
    expect(changed()).toEqual([]);
  });
});
