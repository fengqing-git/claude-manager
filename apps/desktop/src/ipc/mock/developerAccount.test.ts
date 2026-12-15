import { afterEach, describe, expect, it } from 'vitest';
import { DaemonError } from '../errors';
import type { ApiError } from '../types';
import { createMockConnection, type MockConnection } from './index';

let connection: MockConnection | null = null;

/** A mock daemon as the address says: `?dev=`, `?apply=`, `?devKeys=` and `?store=`. */
function connect(query = ''): MockConnection {
  window.history.replaceState(null, '', `/${query}`);
  connection = createMockConnection({ live: false, latency: 0 });
  return connection;
}

afterEach(() => {
  connection?.dispose();
  connection = null;
  window.history.replaceState(null, '', '/');
});

async function refusal(promise: Promise<unknown>): Promise<ApiError> {
  try {
    await promise;
  } catch (error) {
    if (error instanceof DaemonError) return error.apiError;
    throw error;
  }
  throw new Error('it was not refused');
}

const ANSWERS = {
  displayName: ' Mina ',
  contact: 'mina@example.com',
  portfolio: '  ',
  reason: '想做插件。',
};

describe('the mock developer account', () => {
  it('takes an application once, checked as the daemon checks it', async () => {
    const mock = connect();
    expect(await mock.client.call('developer.application', null)).toEqual({
      application: null,
      developer: null,
    });
    const tooLong = { ...ANSWERS, displayName: 'x'.repeat(41) };
    expect((await refusal(mock.client.call('developer.apply', tooLong))).params).toEqual({
      field: 'displayName',
    });
    const { application } = await mock.client.call('developer.apply', ANSWERS);
    expect(application).toMatchObject({
      state: 'pending',
      displayName: 'Mina',
      portfolio: null,
      note: null,
    });
    const again = await refusal(mock.client.call('developer.apply', ANSWERS));
    expect(again.code).toBe('application_pending');
  });

  it('turns away whoever is not a developer, signed out or with the store closed', async () => {
    const mock = connect();
    expect((await refusal(mock.client.call('developer.keys', null))).code).toBe('not_developer');
    connection?.dispose();
    const closed = connect('?store=closed');
    const shut = closed.client.call('developer.application', null);
    expect((await refusal(shut)).code).toBe('store_closed');
    closed.scenarios.auth('signedOut');
    const out = closed.client.call('developer.application', null);
    expect((await refusal(out)).code).toBe('auth_required');
  });

  it('tells a new key once and lists only what tells it apart', async () => {
    const mock = connect('?dev=off');
    const before = await mock.client.call('developer.keys', null);
    const created = await mock.client.call('developer.createKey', {
      name: ' 公司電腦 ',
      scopes: ['stats:read', 'plugins:write'],
      expiresInDays: 30,
    });
    expect(created.secret).toMatch(/^cmdk_[A-Za-z0-9]{40}$/);
    expect(created.key).toMatchObject({
      name: '公司電腦',
      prefix: created.secret.slice(0, 11),
      scopes: ['plugins:write', 'stats:read'],
      state: 'active',
      lastUsedAt: null,
    });
    const after = await mock.client.call('developer.keys', null);
    expect(after).toHaveLength(before.length + 1);
    expect(after[0]?.id).toBe(created.key.id);
    expect(JSON.stringify(after)).not.toContain(created.secret);

    const revoked = await mock.client.call('developer.revokeKey', { id: created.key.id });
    expect(revoked).toMatchObject({ id: created.key.id, state: 'revoked' });
    expect(revoked.revokedAt).not.toBeNull();
    const gone = await refusal(mock.client.call('developer.revokeKey', { id: 'nope' }));
    expect(gone.code).toBe('not_found');
  });

  it('checks a new key, and keeps to ten in use', async () => {
    const mock = connect('?dev=off&devKeys=full');
    const make = (name: string, scopes: ('plugins:write' | 'stats:read')[], days: number) =>
      refusal(mock.client.call('developer.createKey', { name, scopes, expiresInDays: days }));
    expect((await make('', ['stats:read'], 30)).params).toEqual({ field: 'name' });
    expect((await make('CI', [], 30)).params).toEqual({ field: 'scopes' });
    expect((await make('CI', ['stats:read'], 181)).params).toEqual({ field: 'expiresInDays' });
    expect(await make('CI', ['stats:read'], 30)).toMatchObject({
      code: 'too_many_keys',
      params: { limit: '10' },
    });
  });

  it('lets a suspended developer read and revoke keys but make none', async () => {
    const mock = connect('?dev=suspended');
    const status = await mock.client.call('plugin.devStatus', null);
    expect(status).toMatchObject({ access: 'suspended', tier: null, enabled: false });
    const [first] = await mock.client.call('developer.keys', null);
    if (!first) throw new Error('no sample keys');
    const make = mock.client.call('developer.createKey', {
      name: 'CI',
      scopes: ['plugins:write'],
      expiresInDays: 30,
    });
    expect((await refusal(make)).code).toBe('developer_suspended');
    expect(await mock.client.call('developer.revokeKey', { id: first.id })).toMatchObject({
      state: 'revoked',
    });
  });

  it('keeps a profile as the daemon does: https links, pictures checked before sending', async () => {
    const mock = connect('?dev=off&devProfile=empty');
    const { developer, profile } = await mock.client.call('developer.profile', null);
    expect(developer).toMatchObject({ name: 'Zoe Lin', suspended: false });
    expect(profile).toEqual({ website: null, support: null, privacy: null, avatar: null });

    for (const website of ['http://zoe.example.com/', 'zoe.example.com', 'https://10.0.0.1/']) {
      const refused = await refusal(mock.client.call('developer.updateProfile', { website }));
      expect(refused).toMatchObject({ code: 'invalid_request', params: { field: 'website' } });
    }
    expect(
      await mock.client.call('developer.updateProfile', { website: 'https://Zoe.example.com' }),
    ).toMatchObject({ website: 'https://zoe.example.com/', support: null });
    expect(await mock.client.call('developer.updateProfile', { website: '' })).toMatchObject({
      website: null,
    });

    for (const [file, reason] of [
      ['/Users/me/a.gif', 'notPicture'],
      ['/Users/me/huge.png', 'tooLarge'],
      ['/Users/me/wide.jpg', 'tooWide'],
    ] as const) {
      const refused = await refusal(mock.client.call('developer.setAvatar', { file }));
      expect(refused).toMatchObject({ code: 'avatar_invalid', params: { reason } });
    }
    const { avatar } = await mock.client.call('developer.setAvatar', { file: '/Users/me/zoe.png' });
    expect(avatar).toMatch(/^avatars\//);
    expect(await mock.client.call('store.image', { path: avatar ?? '' })).toEqual({
      dataUrl: expect.stringMatching(/^data:image\/svg\+xml/),
    });
    expect(await mock.client.call('developer.removeAvatar', null)).toMatchObject({ avatar: null });
  });

  it('lets a suspended developer read the profile but change nothing', async () => {
    const mock = connect('?dev=suspended');
    const { profile } = await mock.client.call('developer.profile', null);
    expect(profile.website).toMatch(/^https:\/\//);
    for (const call of [
      mock.client.call('developer.updateProfile', { privacy: 'https://zoe.example.com/privacy' }),
      mock.client.call('developer.setAvatar', { file: '/Users/me/zoe.png' }),
      mock.client.call('developer.removeAvatar', null),
    ]) {
      expect((await refusal(call)).code).toBe('developer_suspended');
    }
  });

  it('says a member is signed out to developer mode too', async () => {
    const mock = connect('?dev=off');
    mock.scenarios.auth('signedOut');
    expect(await mock.client.call('plugin.devStatus', null)).toMatchObject({
      access: 'signedOut',
      tier: null,
    });
  });
});
