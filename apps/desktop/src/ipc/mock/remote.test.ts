import { afterEach, describe, expect, it } from 'vitest';
import { DaemonError } from '../errors';
import type { DaemonEvent, PairingView } from '../types';
import { createMockConnection, type MockConnection } from './index';

let connection: MockConnection | null = null;

function connect(): MockConnection {
  connection = createMockConnection({ live: false, latency: 0 });
  return connection;
}

afterEach(() => {
  connection?.dispose();
  connection = null;
});

async function codeOf(promise: Promise<unknown>): Promise<string> {
  try {
    await promise;
  } catch (error) {
    if (error instanceof DaemonError) return error.apiError.code;
    throw error;
  }
  return 'ok';
}

/** Waits for the pairing to reach `state`, as `remote.pairing` reports it. */
function pairingReaches(mock: MockConnection, state: PairingView['state']): Promise<PairingView> {
  return new Promise((resolve) => {
    const stop = mock.client.subscribe((event: DaemonEvent) => {
      if (event.event === 'remote.pairing' && event.data.state === state) {
        stop();
        resolve(event.data);
      }
    });
  });
}

describe('the mock phone remote control', () => {
  it('starts off, with no phones, and turns on without any', async () => {
    const mock = connect();
    const status = await mock.client.call('remote.status', null);
    expect(status).toMatchObject({ isEnabled: false, link: { state: 'off' }, phones: [] });
    const on = await mock.client.call('remote.setEnabled', { enabled: true });
    expect(on).toMatchObject({ isEnabled: true, link: { state: 'idle' } });
    const preferences = await mock.client.call('prefs.get', null);
    expect(preferences.phoneRemote).toBe(true);
  });

  it('connects with two phones, one of them in use', async () => {
    const mock = connect();
    mock.scenarios.phoneRemote('connected');
    const { link, phones } = await mock.client.call('remote.status', null);
    expect(link.state).toBe('connected');
    expect(phones.map((phone) => [phone.name, phone.isOnline, phone.isConnected])).toEqual([
      ['Zoe 的 iPhone', true, true],
      ['工作用 Android', false, false],
    ]);
  });

  it('pairs a phone that scans and is allowed', async () => {
    const mock = connect();
    mock.scenarios.phoneRemote('connected');
    const requested = pairingReaches(mock, 'requested');
    const { qr, expiresAt } = await mock.client.call('remote.pairBegin', null);
    mock.scenarios.phoneScans();
    expect(qr).toMatch(/^[A-Z0-9:.]+$/);
    expect(qr.length).toBeGreaterThan(300);
    expect(Date.parse(expiresAt)).toBeGreaterThan(Date.now());
    expect(await requested).toMatchObject({ name: 'Zoe 的 Pixel', check: '482913' });

    const answer = await mock.client.call('remote.pairAnswer', { allow: true });
    expect(answer).toMatchObject({ state: 'paired', name: 'Zoe 的 Pixel' });
    const { phones, pairing } = await mock.client.call('remote.status', null);
    expect(phones).toHaveLength(3);
    expect(pairing?.state).toBe('paired');
    await mock.client.call('remote.pairCancel', null);
    expect((await mock.client.call('remote.status', null)).pairing).toBeUndefined();
  });

  it('asks the system before making a QR code, and nothing more to allow the phone', async () => {
    const mock = connect();
    mock.scenarios.phoneRemote('connected');
    mock.scenarios.presenceAnswers('cancelled');
    expect(await codeOf(mock.client.call('remote.pairBegin', null))).toBe('presence_cancelled');
    expect((await mock.client.call('remote.status', null)).pairing).toBeUndefined();

    mock.scenarios.presenceAnswers('verified');
    const requested = pairingReaches(mock, 'requested');
    await mock.client.call('remote.pairBegin', null);
    mock.scenarios.phoneScans();
    await requested;
    // A dialog now would be cancelled, but allowing shows none.
    mock.scenarios.presenceAnswers('cancelled');
    const answer = await mock.client.call('remote.pairAnswer', { allow: true });
    expect(answer).toMatchObject({ state: 'paired', name: 'Zoe 的 Pixel' });
    expect(answer).not.toHaveProperty('isUnverified');
    const { phones } = await mock.client.call('remote.status', null);
    expect(phones.at(-1)).toMatchObject({
      name: 'Zoe 的 Pixel',
      canSend: true,
      canAnswer: true,
      canUseFullAccess: false,
    });

    // Full access along with the pairing asks once more.
    mock.scenarios.presenceAnswers('verified');
    const again = pairingReaches(mock, 'requested');
    await mock.client.call('remote.pairBegin', null);
    mock.scenarios.phoneScans();
    await again;
    mock.scenarios.presenceAnswers('cancelled');
    expect(
      await codeOf(mock.client.call('remote.pairAnswer', { allow: true, canUseFullAccess: true })),
    ).toBe('presence_cancelled');
    expect((await mock.client.call('remote.status', null)).pairing?.state).toBe('requested');
  });

  it('says a pairing was added without the system when it had nothing to verify with', async () => {
    const mock = connect();
    mock.scenarios.phoneRemote('connected');
    mock.scenarios.presenceAnswers('unavailable');
    const requested = pairingReaches(mock, 'requested');
    await mock.client.call('remote.pairBegin', null);
    mock.scenarios.phoneScans();
    await requested;
    const paired = pairingReaches(mock, 'paired');
    expect(await mock.client.call('remote.pairAnswer', { allow: true })).toMatchObject({
      state: 'paired',
      isUnverified: true,
    });
    expect(await paired).toMatchObject({ isUnverified: true });
  });

  it('gives up a QR code still being verified for once it is cancelled', async () => {
    const mock = connect();
    mock.scenarios.phoneRemote('connected');
    await mock.client.call('remote.status', null);
    const begun = codeOf(mock.client.call('remote.pairBegin', null));
    await mock.client.call('remote.pairCancel', null);
    expect(await begun).toBe('cancelled');
    expect((await mock.client.call('remote.status', null)).pairing).toBeUndefined();
  });

  it('asks the system before turning phone remote on, never to turn it off', async () => {
    const mock = connect();
    await mock.client.call('remote.status', null);
    mock.scenarios.presenceAnswers('cancelled');
    expect(await codeOf(mock.client.call('remote.setEnabled', { enabled: true }))).toBe(
      'presence_cancelled',
    );
    expect((await mock.client.call('remote.status', null)).isEnabled).toBe(false);
    expect((await mock.client.call('prefs.get', null)).phoneRemote).toBe(false);

    mock.scenarios.presenceAnswers('verified');
    expect(await mock.client.call('remote.setEnabled', { enabled: true })).toMatchObject({
      isEnabled: true,
    });
    mock.scenarios.presenceAnswers('cancelled');
    expect(await mock.client.call('remote.setEnabled', { enabled: false })).toMatchObject({
      isEnabled: false,
    });
  });

  it('asks the system before turning any of a phone’s switches on, and changes nothing on a miss', async () => {
    const mock = connect();
    mock.scenarios.phoneRemote('connected');
    mock.scenarios.presenceAnswers('cancelled');
    const [phone] = (await mock.client.call('remote.status', null)).phones;
    expect(phone).toMatchObject({ canSend: true, canAnswer: true, canUseFullAccess: false });
    const id = phone?.id ?? '';
    // Off, and a new name, never ask.
    await mock.client.call('remote.phoneSet', { phone: id, canSend: false });
    await mock.client.call('remote.phoneSet', { phone: id, canAnswer: false });
    await mock.client.call('remote.phoneSet', { phone: id, canUseFullAccess: false });
    await mock.client.call('remote.phoneSet', { phone: id, name: '隨身的 iPhone' });

    expect(
      await codeOf(mock.client.call('remote.phoneSet', { phone: id, canSend: true, name: 'x' })),
    ).toBe('presence_cancelled');
    expect(
      await codeOf(
        mock.client.call('remote.phoneSet', { phone: id, canSend: true, canAnswer: true }),
      ),
    ).toBe('presence_cancelled');
    expect(
      await codeOf(
        mock.client.call('remote.phoneSet', {
          phone: id,
          canSend: true,
          canAnswer: true,
          canUseFullAccess: true,
        }),
      ),
    ).toBe('presence_cancelled');
    // The third miss in a row pauses the next dialog.
    expect(await codeOf(mock.client.call('remote.phoneSet', { phone: id, canSend: true }))).toBe(
      'rate_limited',
    );
    const [kept] = (await mock.client.call('remote.status', null)).phones;
    expect(kept).toMatchObject({
      name: '隨身的 iPhone',
      canSend: false,
      canAnswer: false,
      canUseFullAccess: false,
    });

    const fresh = connect();
    fresh.scenarios.phoneRemote('connected');
    fresh.scenarios.presenceAnswers('unavailable');
    const [first] = (await fresh.client.call('remote.status', null)).phones;
    const firstId = first?.id ?? '';
    await fresh.client.call('remote.phoneSet', { phone: firstId, canSend: false });
    expect(
      await fresh.client.call('remote.phoneSet', {
        phone: firstId,
        canSend: true,
        canAnswer: true,
      }),
    ).toMatchObject({ canSend: true, canAnswer: true, isUnverified: true });
    const given = await fresh.client.call('remote.phoneSet', {
      phone: firstId,
      canUseFullAccess: true,
    });
    expect(given).toMatchObject({ canUseFullAccess: true, isUnverified: true });
    const [stored] = (await fresh.client.call('remote.status', null)).phones;
    expect(stored).toMatchObject({ canSend: true, canUseFullAccess: true });
    expect(stored?.isUnverified).toBeUndefined();
    mock.dispose();
  });

  it('keeps each switch over the one it builds on, as the daemon does', async () => {
    const mock = connect();
    mock.scenarios.phoneRemote('connected');
    const [phone] = (await mock.client.call('remote.status', null)).phones;
    const id = phone?.id ?? '';
    const all = await mock.client.call('remote.phoneSet', { phone: id, canUseFullAccess: true });
    expect(all).toMatchObject({ canSend: true, canAnswer: true, canUseFullAccess: true });
    expect(
      await mock.client.call('remote.phoneSet', { phone: id, canAnswer: false }),
    ).toMatchObject({ canSend: true, canAnswer: false, canUseFullAccess: false });
    const refused = mock.client.call('remote.phoneSet', { phone: id, canUseFullAccess: true });
    await expect(refused).rejects.toMatchObject({
      apiError: { code: 'invalid_request', params: { needs: 'canAnswer' } },
    });
    expect(await mock.client.call('remote.phoneSet', { phone: id, canSend: false })).toMatchObject({
      canSend: false,
      canAnswer: false,
      canUseFullAccess: false,
    });
    const blind = mock.client.call('remote.phoneSet', { phone: id, canAnswer: true });
    await expect(blind).rejects.toMatchObject({
      apiError: { code: 'invalid_request', params: { needs: 'canSend' } },
    });
    mock.dispose();
  });

  it('keeps starting and stopping accounts off until asked, over sending alone', async () => {
    const mock = connect();
    mock.scenarios.phoneRemote('connected');
    const [phone] = (await mock.client.call('remote.status', null)).phones;
    const id = phone?.id ?? '';
    expect(phone?.canStartStop).toBe(false);
    await mock.client.call('remote.phoneSet', { phone: id, canAnswer: false });
    const on = await mock.client.call('remote.phoneSet', { phone: id, canStartStop: true });
    expect(on).toMatchObject({ canSend: true, canAnswer: false, canStartStop: true });
    expect(await mock.client.call('remote.phoneSet', { phone: id, canSend: false })).toMatchObject({
      canSend: false,
      canStartStop: false,
    });
    const blind = mock.client.call('remote.phoneSet', { phone: id, canStartStop: true });
    await expect(blind).rejects.toMatchObject({
      apiError: { code: 'invalid_request', params: { needs: 'canSend' } },
    });
    mock.dispose();
  });

  it('runs the scripted endings: expired, refused at the keychain, and two phones on one code', async () => {
    const mock = connect();
    mock.scenarios.phoneRemote('expired');
    const expired = pairingReaches(mock, 'expired');
    await mock.client.call('remote.pairBegin', null);
    await expired;

    mock.scenarios.phoneRemote('refused');
    const asked = pairingReaches(mock, 'requested');
    await mock.client.call('remote.pairBegin', null);
    mock.scenarios.phoneScans();
    await asked;
    expect(await codeOf(mock.client.call('remote.pairAnswer', { allow: true }))).toBe(
      'keychain_failed',
    );
    expect((await mock.client.call('remote.status', null)).pairing?.state).toBe('refused');

    mock.scenarios.phoneRemote('conflict');
    const conflict = pairingReaches(mock, 'conflict');
    await mock.client.call('remote.pairBegin', null);
    mock.scenarios.phoneScans();
    await conflict;
    expect(await codeOf(mock.client.call('remote.pairAnswer', { allow: true }))).toBe('not_found');
  });

  it('refuses what the daemon refuses', async () => {
    const mock = connect();
    expect(await codeOf(mock.client.call('remote.pairBegin', null))).toBe('invalid_request');
    mock.scenarios.phoneRemote('limitReached');
    expect(await codeOf(mock.client.call('remote.pairBegin', null))).toBe('phone_limit_reached');
    mock.scenarios.phoneRemote('keychainFailed');
    expect(await codeOf(mock.client.call('remote.pairBegin', null))).toBe('keychain_failed');
    const [phone] = (await mock.client.call('remote.status', null)).phones;
    if (!phone) throw new Error('no phone');
    expect(await codeOf(mock.client.call('remote.phoneSet', { phone: phone.id, name: ' x' }))).toBe(
      'invalid_name',
    );
    expect(await codeOf(mock.client.call('remote.activity', { phone: phone.id, limit: 51 }))).toBe(
      'invalid_request',
    );
    expect(
      await codeOf(mock.client.call('remote.phoneRemove', { phone: 'nope', signOut: false })),
    ).toBe('not_found');
  });

  it('comes back from a paused connection when asked', async () => {
    const mock = connect();
    mock.scenarios.phoneRemote('replaced');
    await mock.client.call('remote.reconnect', null);
    expect((await mock.client.call('remote.status', null)).link.state).not.toBe('retrying');
    await new Promise((resolve) => setTimeout(resolve, 60));
    expect((await mock.client.call('remote.status', null)).link.state).toBe('connected');
  });

  it('removes a phone, and keeps a notice to sign it out again when the server fails', async () => {
    const mock = connect();
    mock.scenarios.phoneRemote('connected');
    const [first, second] = (await mock.client.call('remote.status', null)).phones;
    if (!first || !second) throw new Error('no phones');
    expect(
      await mock.client.call('remote.phoneRemove', { phone: first.id, signOut: true }),
    ).toEqual({ isSignedOut: true });
    mock.scenarios.failPhoneSignOuts(true);
    expect(
      await mock.client.call('remote.phoneRemove', { phone: second.id, signOut: true }),
    ).toEqual({ isSignedOut: false });
    const [notice] = (await mock.client.call('remote.status', null)).notices ?? [];
    expect(notice).toMatchObject({ kind: 'signOutFailed', name: '工作用 Android' });
    if (!notice) throw new Error('no notice');
    const retry = { device: notice.device };
    expect(await mock.client.call('remote.phoneSignOut', retry)).toEqual({ isSignedOut: false });
    mock.scenarios.failPhoneSignOuts(false);
    expect(await mock.client.call('remote.phoneSignOut', retry)).toEqual({ isSignedOut: true });
    expect((await mock.client.call('remote.status', null)).notices).toBeUndefined();
    expect(await codeOf(mock.client.call('remote.noticeDismiss', retry))).toBe('not_found');
  });

  it('says why it is idle or retrying', async () => {
    const mock = connect();
    const on = await mock.client.call('remote.setEnabled', { enabled: true });
    expect(on.link).toMatchObject({ state: 'idle', reason: 'noPhones' });
    mock.scenarios.phoneRemote('deviceLimit');
    const { link } = await mock.client.call('remote.status', null);
    expect(link).toMatchObject({ state: 'retrying', reason: 'deviceLimit' });
    mock.scenarios.phoneRemote('connected');
    await mock.client.call('remote.status', null);
    // Signed in without the account server: the connection retries, like any outage.
    mock.scenarios.auth('offline');
    await new Promise((resolve) => setTimeout(resolve, 0));
    const offline = (await mock.client.call('remote.status', null)).link;
    expect(offline).toMatchObject({ state: 'retrying', reason: 'unreachable' });
    expect(offline.retryAt).toBeDefined();
    expect(await codeOf(mock.client.call('remote.pairBegin', null))).toBe('server_unreachable');
    mock.scenarios.auth('online');
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect((await mock.client.call('remote.status', null)).link.state).not.toBe('retrying');
  });

  it('holds a phone that signs in while its own pairing is open, as the daemon does', async () => {
    const mock = connect();
    mock.scenarios.phoneRemote('connected');
    await mock.client.call('remote.pairBegin', null);
    mock.scenarios.newPhoneSignsIn();
    expect((await mock.client.call('remote.status', null)).notices).toBeUndefined();
    await mock.client.call('remote.pairCancel', null);
    const { notices } = await mock.client.call('remote.status', null);
    expect(notices?.map((notice) => [notice.kind, notice.name])).toEqual([
      ['newPhone', 'Galaxy S25'],
    ]);
  });

  it('forgets every phone when the member signs out', async () => {
    const mock = connect();
    mock.scenarios.phoneRemote('connected');
    // Events only flow once the connection is up.
    await mock.client.call('remote.status', null);
    mock.scenarios.auth('signedOut');
    await new Promise((resolve) => setTimeout(resolve, 0));
    const status = await mock.client.call('remote.status', null);
    expect(status.phones).toEqual([]);
    expect(status.link.state).toBe('idle');
    expect(status.isEnabled).toBe(true);
  });
});
