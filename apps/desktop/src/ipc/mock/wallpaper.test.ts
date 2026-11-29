import { describe, expect, it, vi } from 'vitest';
import { base64Of } from '@/features/accounts/avatar/pictureFile';
import {
  MAX_WALLPAPER_BYTES,
  uploadWallpaper,
  WALLPAPER_CHUNK_BYTES,
} from '@/features/wallpaper/wallpaperFile';
import type { DaemonClient } from '../client';
import { createMockConnection } from '.';

const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13]);

function connect() {
  const connection = createMockConnection({ live: false, latency: 0 });
  return connection.client;
}

async function set(client: DaemonClient, bytes: Uint8Array) {
  return client.call('wallpaper.set', { upload: await uploadWallpaper(client, bytes) });
}

describe('the mock wallpaper', () => {
  it('keeps a picture under a version the preferences name, and lets it go', async () => {
    const client = connect();
    expect(await client.call('wallpaper.get', {})).toBeNull();
    const preferences = await set(client, PNG);
    const { version } = preferences.wallpaper;
    expect(version).toMatch(/^[0-9a-f]{16}$/);
    const picture = await client.call('wallpaper.get', { maxEdge: 2560 });
    expect(picture?.version).toBe(version);
    expect(picture?.dataUrl).toMatch(/^data:image\//);

    const cleared = await client.call('wallpaper.clear', null);
    expect(cleared.wallpaper.version).toBeNull();
    expect(await client.call('wallpaper.get', {})).toBeNull();
  });

  it('refuses what is not a picture, or is too large, as the background service does', async () => {
    const client = connect();
    await expect(set(client, new TextEncoder().encode('hello'))).rejects.toMatchObject({
      apiError: { code: 'avatar_invalid' },
    });
    await expect(
      client.call('wallpaper.beginUpload', { size: MAX_WALLPAPER_BYTES + 1 }),
    ).rejects.toMatchObject({ apiError: { code: 'avatar_invalid' } });
    const { upload } = await client.call('wallpaper.beginUpload', { size: 8 });
    await expect(
      client.call('wallpaper.uploadChunk', { upload, offset: 0, data: '***' }),
    ).rejects.toMatchObject({ apiError: { code: 'avatar_invalid' } });
    await expect(
      client.call('wallpaper.uploadChunk', { upload, offset: 4, data: base64Of(PNG.slice(4, 8)) }),
    ).rejects.toMatchObject({ apiError: { code: 'invalid_request' } });
    await client.call('wallpaper.uploadChunk', {
      upload,
      offset: 0,
      data: base64Of(PNG.slice(0, 4)),
    });
    await expect(client.call('wallpaper.set', { upload })).rejects.toMatchObject({
      apiError: { code: 'invalid_request' },
    });
    await expect(client.call('wallpaper.set', { upload })).rejects.toMatchObject({
      apiError: { code: 'not_found' },
    });
    await expect(client.call('wallpaper.get', { maxEdge: 100 })).rejects.toMatchObject({
      apiError: { code: 'invalid_request' },
    });
    expect((await client.call('prefs.get', null)).wallpaper.version).toBeNull();
  });

  it('takes a picture larger than one request, chunk by chunk', async () => {
    const client = connect();
    const bytes = new Uint8Array(WALLPAPER_CHUNK_BYTES * 2 + 5);
    bytes.set(PNG);
    const call = vi.spyOn(client, 'call');
    const { wallpaper } = await set(client, bytes);
    expect(wallpaper.version).toMatch(/^[0-9a-f]{16}$/);
    const chunks = call.mock.calls.filter(([method]) => method === 'wallpaper.uploadChunk');
    expect(chunks.map(([, params]) => (params as { offset: number }).offset)).toEqual([
      0,
      WALLPAPER_CHUNK_BYTES,
      WALLPAPER_CHUNK_BYTES * 2,
    ]);
  });

  it('changes how it shows through the preferences, within their ranges, never which it is', async () => {
    const client = connect();
    const { wallpaper } = await client.call('prefs.update', {
      wallpaper: { dim: 55, blur: 0, fit: 'fit' },
    });
    expect(wallpaper).toEqual({ version: null, dim: 55, blur: 0, fit: 'fit' });
    await expect(client.call('prefs.update', { wallpaper: { dim: 81 } })).rejects.toMatchObject({
      apiError: { code: 'invalid_request' },
    });
    await expect(client.call('prefs.update', { wallpaper: { blur: 41 } })).rejects.toMatchObject({
      apiError: { code: 'invalid_request' },
    });
  });
});
