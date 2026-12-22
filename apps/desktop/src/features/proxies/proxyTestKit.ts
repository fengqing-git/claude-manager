// Test helpers: a SOCKS5 server behind a front node, the one SOCKS5 proxy that is kept as a link,
// and a saved proxy that goes through another one. Only tests import this.
import type { UserEvent } from '@testing-library/user-event';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { ProxyId } from '@/ipc/types';

const exit = {
  tag: 'exit',
  protocol: 'socks',
  settings: {
    servers: [
      { address: '203.0.113.50', port: 1080, users: [{ user: 'demo', pass: 'mock-password' }] },
    ],
  },
  streamSettings: { sockopt: { dialerProxy: 'front' } },
};

const front = {
  tag: 'front',
  protocol: 'shadowsocks',
  settings: {
    servers: [
      {
        address: 'front.example.com',
        port: 8388,
        method: 'aes-256-gcm',
        password: 'mock-password',
      },
    ],
  },
};

/** The Xray JSON to paste for it. */
export const CHAINED_SOCKS5 = JSON.stringify({ outbounds: [exit, front] });
/** The same without the front node it names. */
export const EXIT_ALONE = JSON.stringify(exit);

/** Has a saved proxy go through another one first, as its editor saves it. */
export async function goThrough(connection: MockConnection, id: ProxyId, front: ProxyId) {
  await connection.client.call('proxy.update', { id, front: { set: front } });
}

/** A mock daemon that has it saved as "Static IP". */
export async function connectionWithChainedSocks5() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const proxy = await connection.client.call('proxy.create', {
    name: 'Static IP',
    host: '',
    port: 0,
    credentials: null,
    link: CHAINED_SOCKS5,
  });
  return { connection, proxy };
}

/** Fills an empty field in one go: every typed letter draws the whole sheet again. */
export async function fill(user: UserEvent, field: HTMLElement, text: string) {
  await user.click(field);
  await user.paste(text);
}

/** The params of each call to `methods`, in order. */
export function recordCalls(connection: MockConnection, methods: readonly string[]) {
  const calls: { method: string; params: Record<string, unknown> }[] = [];
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) => {
    if (methods.includes(method)) calls.push({ method, params: params as Record<string, unknown> });
    return call(method as never, params as never);
  }) as typeof connection.client.call;
  return calls;
}
