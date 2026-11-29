import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { MOCK_EMAIL_CODE } from './mockAuth';

function connect() {
  return createMockConnection({ live: false, latency: 0 });
}

async function waitConnected(connection: ReturnType<typeof connect>) {
  await connection.client.call('auth.status', null);
}

const EVERY_WAY = { github: true, google: true, passkey: true };
const NO_WAY = { github: false, google: false, passkey: false };

describe('the mock membership', () => {
  it('starts signed in as Zoe, with nothing about plans or limits', async () => {
    const connection = connect();
    const status = await connection.client.call('auth.status', null);
    expect(status).toMatchObject({
      state: 'signedIn',
      user: { email: 'zoe@example.com', username: 'Zoe' },
    });
    expect(Object.keys(status).sort()).toEqual(['announcements', 'server', 'state', 'user']);
    connection.dispose();
  });

  it('registers with an email code and a human check, nothing more', async () => {
    const connection = connect();
    const { client } = connection;
    await waitConnected(connection);
    connection.scenarios.auth('signedOut');
    await expect(
      client.call('auth.sendCode', {
        email: 'zoe@example.com',
        purpose: 'register',
        turnstileToken: 't1',
      }),
    ).rejects.toMatchObject({ apiError: { code: 'email_taken' } });
    await expect(
      client.call('auth.sendCode', {
        email: 'new@example.com',
        purpose: 'register',
        turnstileToken: 't1',
      }),
    ).rejects.toMatchObject({ apiError: { code: 'turnstile_failed' } });
    await client.call('auth.sendCode', {
      email: 'new@example.com',
      purpose: 'register',
      turnstileToken: 't2',
    });
    await expect(
      client.call('auth.sendCode', {
        email: 'new@example.com',
        purpose: 'register',
        turnstileToken: 't3',
      }),
    ).rejects.toMatchObject({ apiError: { code: 'rate_limited', params: { retryAfter: '60' } } });
    await expect(
      client.call('auth.register', { email: 'new@example.com', code: '000000' }),
    ).rejects.toMatchObject({ apiError: { code: 'email_code_invalid' } });
    const status = await client.call('auth.register', {
      email: 'New@Example.com',
      code: MOCK_EMAIL_CODE,
    });
    expect(status).toMatchObject({
      state: 'signedIn',
      user: { email: 'new@example.com', username: 'new' },
    });
    connection.dispose();
  });

  it('sends codes without a human check while the server has it switched off', async () => {
    const connection = connect();
    const { client } = connection;
    await waitConnected(connection);
    connection.scenarios.auth('signedOut');
    const code = { email: 'zoe@example.com', purpose: 'login', turnstileToken: '' } as const;
    expect(await client.call('auth.signInOptions', null)).toEqual({
      turnstile: true,
      methods: EVERY_WAY,
    });
    await expect(client.call('auth.sendCode', code)).rejects.toMatchObject({
      apiError: { code: 'turnstile_failed' },
    });

    connection.scenarios.auth('turnstileOff');
    expect(await client.call('auth.signInOptions', null)).toMatchObject({ turnstile: false });
    await client.call('auth.sendCode', code);
    // Unreachable, the daemon can't ask, so the check stays and the browser's ways go.
    connection.scenarios.auth('signedOutOffline');
    expect(await client.call('auth.signInOptions', null)).toEqual({
      turnstile: true,
      methods: NO_WAY,
    });

    connection.scenarios.auth('signedOut');
    connection.scenarios.auth('turnstileOff');
    expect(await client.call('auth.signInOptions', null)).toMatchObject({ turnstile: true });
    await expect(
      client.call('auth.sendCode', { ...code, email: 'banned@example.com' }),
    ).rejects.toMatchObject({ apiError: { code: 'turnstile_failed' } });
    connection.dispose();
  });

  it('stays signed in without the server, and only signed out refuses accounts', async () => {
    const connection = connect();
    const { client } = connection;
    await waitConnected(connection);
    const [first] = await client.call('instance.list', null);
    const id = first?.instance.id ?? '';
    connection.scenarios.auth('offline');
    const offline = await client.call('auth.status', null);
    expect(offline).toMatchObject({ state: 'signedIn', user: { email: 'zoe@example.com' } });
    expect(offline.offlineSince).toBeDefined();
    await client.call('instance.stop', { instance: id, force: true });
    await expect(
      client.call('instance.start', { instance: id, wait: false }),
    ).resolves.toBeDefined();
    // Changing the profile needs the server.
    await expect(client.call('profile.update', { username: 'Ada Wong' })).rejects.toMatchObject({
      apiError: { code: 'server_unreachable' },
    });

    connection.scenarios.auth('signedOut');
    await expect(
      client.call('instance.start', { instance: id, wait: false }),
    ).rejects.toMatchObject({ apiError: { code: 'auth_required' } });
    await expect(client.call('instance.create', { name: 'Extra' })).rejects.toMatchObject({
      apiError: { code: 'auth_required' },
    });
    connection.dispose();
  });

  it('signs in in the browser a moment later, as the first user, linking the account', async () => {
    const connection = connect();
    const { client } = connection;
    await waitConnected(connection);
    connection.scenarios.auth('signedOut');
    const { url } = await client.call('auth.startWebSignIn', { method: 'google' });
    // A page of the mock's own, never a real site.
    expect(new URL(url).origin).toBe(window.location.origin);
    expect(new URL(url).pathname).toBe('/src/ipc/mock/auth/browser.html');
    expect(await client.call('auth.status', null)).toMatchObject({
      state: 'signedOut',
      webSignIn: { method: 'google', state: 'waiting' },
    });

    await vi.waitFor(async () =>
      expect((await client.call('auth.status', null)).state).toBe('signedIn'),
    );
    const status = await client.call('auth.status', null);
    expect(status.user?.email).toBe('zoe@example.com');
    expect(status.webSignIn).toBeUndefined();
    const identities = await client.call('auth.identities', null);
    expect(identities.map((identity) => identity.provider)).toEqual(['github', 'google']);
    connection.dispose();
  });

  it('says why a sign-in in the browser failed, until it is put away', async () => {
    const connection = connect();
    const { client } = connection;
    await waitConnected(connection);
    connection.scenarios.auth('signedOut');
    connection.scenarios.auth('webSignInDenied');
    await client.call('auth.startWebSignIn', { method: 'github' });
    await vi.waitFor(async () =>
      expect((await client.call('auth.status', null)).webSignIn).toEqual({
        method: 'github',
        state: 'failed',
        problem: 'access_denied',
      }),
    );
    const after = await client.call('auth.cancelWebSignIn', null);
    expect(after).toMatchObject({ state: 'signedOut' });
    expect(after.webSignIn).toBeUndefined();
    connection.dispose();
  });

  it('waits for as long as the browser stays away, and another start takes over', async () => {
    const connection = connect();
    const { client } = connection;
    await waitConnected(connection);
    connection.scenarios.auth('signedOut');
    connection.scenarios.auth('webSignInWaits');
    await client.call('auth.startWebSignIn', { method: 'github' });
    await client.call('auth.startWebSignIn', { method: 'passkey' });
    await new Promise((resolve) => setTimeout(resolve, 60));
    expect((await client.call('auth.status', null)).webSignIn).toEqual({
      method: 'passkey',
      state: 'waiting',
    });
    connection.scenarios.auth('webSignInTimedOut');
    expect((await client.call('auth.status', null)).webSignIn).toEqual({
      method: 'passkey',
      state: 'failed',
      problem: 'timed_out',
    });
    connection.dispose();
  });

  it('offers nothing in the browser, and has no passkeys, on a server from before them', async () => {
    const connection = connect();
    const { client } = connection;
    await waitConnected(connection);
    connection.scenarios.auth('webSignInUnknown');
    await expect(client.call('auth.passkeys', null)).rejects.toMatchObject({
      apiError: { code: 'not_found' },
    });
    await expect(client.call('auth.identities', null)).rejects.toMatchObject({
      apiError: { code: 'not_found' },
    });
    connection.scenarios.auth('signedOut');
    expect((await client.call('auth.signInOptions', null)).methods).toEqual(NO_WAY);
    await expect(client.call('auth.startWebSignIn', { method: 'github' })).rejects.toMatchObject({
      apiError: { code: 'invalid_request' },
    });
    connection.dispose();
  });

  it('lists, adds and removes the passkeys of whoever is signed in', async () => {
    const connection = connect();
    const { client } = connection;
    await waitConnected(connection);
    const names = async () =>
      (await client.call('auth.passkeys', null)).map((passkey) => passkey.name);
    expect(await names()).toEqual(['iCloud Keychain', '1Password']);

    await client.call('auth.removePasskey', { id: 'pk-1password' });
    expect(await names()).toEqual(['iCloud Keychain']);
    await expect(client.call('auth.removePasskey', { id: 'pk-1password' })).rejects.toMatchObject({
      apiError: { code: 'not_found' },
    });

    const { url } = await client.call('auth.addPasskey', null);
    expect(new URL(url).searchParams.get('purpose')).toBe('passkey');
    await vi.waitFor(async () => expect(await names()).toHaveLength(2));

    connection.scenarios.auth('signedOut');
    await expect(client.call('auth.passkeys', null)).rejects.toMatchObject({
      apiError: { code: 'auth_required' },
    });
    connection.dispose();
  });
});
