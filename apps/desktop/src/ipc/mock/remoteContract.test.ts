import { afterEach, describe, expect, it } from 'vitest';
import { DaemonError } from '../errors';
import type { PairedPhone, RemoteStatus } from '../types';
import { createMockConnection, type MockConnection } from './index';
import contract from './remoteContract.json';

/**
 * The scenarios of `remoteContract.json` against the mock background service. The real one runs
 * the same file (`crates/cm-daemon/tests/remote/contract.rs`), so both show the app the same
 * `remote.changed` views in the same order.
 */

interface View {
  enabled: boolean;
  link: string;
  phones: string[];
  pairing: string | null;
  notices: string[];
}

interface Step {
  do: string;
  expect: View[];
  signOut?: boolean;
  error?: string;
  params?: Record<string, string>;
  result?: unknown;
}

function phoneView(phone: PairedPhone): string {
  return [
    phone.isOnline ? 'on' : 'off',
    phone.isConnected ? '+used' : '',
    phone.isSignedOut ? '+signedOut' : '',
    phone.canSend ? '' : '-send',
    phone.canAnswer ? '' : '-answer',
    phone.canUseFullAccess ? '+full' : '',
  ].join('');
}

function view(status: RemoteStatus): View {
  const { state, reason } = status.link;
  return {
    enabled: status.isEnabled,
    link: reason ? `${state}/${reason}` : state,
    phones: status.phones.map(phoneView),
    pairing: status.pairing?.state ?? null,
    notices: (status.notices ?? []).map((notice) => notice.kind),
  };
}

const same = (a: View | undefined, b: View) => JSON.stringify(a) === JSON.stringify(b);

let connection: MockConnection | null = null;

afterEach(() => {
  connection?.dispose();
  connection = null;
});

/** What a step does to the mock; the real daemon's test does the same with a relay and phones. */
async function run(mock: MockConnection, step: Step): Promise<unknown> {
  const { client, scenarios } = mock;
  const status = await client.call('remote.status', null);
  const firstNotice = () => status.notices?.[0]?.device ?? '';
  const firstPhone = () => status.phones[0]?.id ?? '';
  switch (step.do) {
    case 'enable':
    case 'disable':
      return client.call('remote.setEnabled', { enabled: step.do === 'enable' });
    case 'pairBegin':
      return client.call('remote.pairBegin', null);
    case 'phoneScans':
      return scenarios.phoneScans();
    case 'secondPhoneScans':
      return scenarios.secondPhoneScans();
    case 'phoneWithdraws':
      return scenarios.phoneWithdraws();
    case 'allow':
    case 'decline':
      return client.call('remote.pairAnswer', { allow: step.do === 'allow' });
    case 'cancel':
      return client.call('remote.pairCancel', null);
    case 'phoneConnects':
      return scenarios.phoneConnects();
    case 'fullAccess':
      return client.call('remote.phoneSet', { phone: firstPhone(), canUseFullAccess: true });
    case 'newPhone':
      return scenarios.newPhoneSignsIn();
    case 'dismissNotice':
      return client.call('remote.noticeDismiss', { device: firstNotice() });
    case 'signOutsFail':
    case 'signOutsWork':
      return scenarios.failPhoneSignOuts(step.do === 'signOutsFail');
    case 'signOutNotice':
      return client.call('remote.phoneSignOut', { device: firstNotice() });
    case 'removePhone':
      return client.call('remote.phoneRemove', {
        phone: firstPhone(),
        signOut: step.signOut ?? false,
      });
    case 'signOutMember':
      return client.call('auth.logout', null);
    default:
      throw new Error(`unknown step ${step.do}`);
  }
}

const settle = (milliseconds: number) =>
  new Promise((resolve) => setTimeout(resolve, milliseconds));

describe('the mock phone remote control keeps the contract the daemon keeps', () => {
  it.each(Object.entries(contract.scenarios))('%s', async (_name, steps) => {
    const mock = createMockConnection({ live: false, latency: 0 });
    connection = mock;
    const start = view(await mock.client.call('remote.status', null));
    expect(start).toEqual(contract.start);
    let last: View = start;
    let seen: View[] = [];
    mock.client.subscribe((event) => {
      if (event.event !== 'remote.changed') return;
      const next = view(event.data);
      if (same(last, next)) return;
      last = next;
      seen.push(next);
    });

    for (const [index, step] of (steps as Step[]).entries()) {
      seen = [];
      const label = `${index}: ${step.do}`;
      let outcome: unknown;
      try {
        outcome = await run(mock, step);
        expect(step.error, label).toBeUndefined();
      } catch (error) {
        if (!(error instanceof DaemonError)) throw error;
        expect(error.apiError.code, label).toBe(step.error);
        if (step.params) expect(error.apiError.params, label).toMatchObject(step.params);
      }
      if (step.result !== undefined) expect(outcome, label).toEqual(step.result);
      const wanted = step.expect.at(-1);
      for (let waited = 0; waited < 2_000; waited += 10) {
        if (wanted ? same(last, wanted) : waited >= 60) break;
        await settle(10);
      }
      expect(seen, label).toEqual(step.expect);
    }
  });
});
