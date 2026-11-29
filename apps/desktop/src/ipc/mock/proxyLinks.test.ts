import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { toApiError } from '../errors';
import type { ApiError } from '../types';
import { ids, MOCK_LINKS } from './fixtures';
import { ProxyLinkError, parseMockLink } from './proxyLinks';

const UUID = '9b2f4c1e-7a3d-4e8b-a1c5-0d6e2f3a4b5c';

function base64(text: string): string {
  return btoa(String.fromCharCode(...new TextEncoder().encode(text)));
}

function base64url(text: string): string {
  return base64(text).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

function preview(link: string) {
  return parseMockLink(link).preview;
}

/** The message a link is refused with. */
function refusal(link: string): string {
  try {
    parseMockLink(link);
  } catch (error) {
    if (error instanceof ProxyLinkError) return error.message;
    throw error;
  }
  throw new Error(`accepted ${link}`);
}

describe('the mock link reader', () => {
  it('reads VLESS links: REALITY with Vision, and transports over TLS', () => {
    expect(parseMockLink(MOCK_LINKS.singapore)).toEqual({
      preview: {
        protocol: 'vless',
        host: 'sg.example.net',
        port: 443,
        detail: 'REALITY · Vision',
        name: 'Singapore',
        hasCredentials: false,
        insecure: false,
      },
      credentials: null,
    });
    expect(
      preview(
        `vless://${UUID}@Edge.Example.com:8443?type=ws&security=tls&path=%2Fws#CDN%20edge%20`,
      ),
    ).toMatchObject({
      host: 'edge.example.com',
      port: 8443,
      detail: 'WebSocket · TLS',
      name: 'CDN edge',
    });
    expect(preview(`vless://${UUID}@g.example.com:443?type=grpc&security=reality`)).toMatchObject({
      detail: 'gRPC · REALITY',
      name: null,
    });
    expect(preview(`vless://${UUID}@plain.example.com:80`).detail).toBeNull();
  });

  it('reads VMess links from their encoded JSON, name included', () => {
    const body = {
      v: '2',
      ps: '東京 VMess',
      add: 'vm.example.org',
      port: '443',
      id: UUID,
      aid: '0',
      scy: 'auto',
      net: 'ws',
      type: 'none',
      host: 'vm.example.org',
      path: '/v',
      tls: 'tls',
      sni: 'vm.example.org',
    };
    expect(preview(`vmess://${base64(JSON.stringify(body))}`)).toEqual({
      protocol: 'vmess',
      host: 'vm.example.org',
      port: 443,
      detail: 'WebSocket · TLS',
      name: '東京 VMess',
      hasCredentials: false,
      insecure: false,
    });
    const tcp = { ...body, ps: '', net: 'tcp', tls: '', port: 8080 };
    expect(preview(`vmess://${base64(JSON.stringify(tcp))}`)).toMatchObject({
      port: 8080,
      detail: null,
      name: null,
    });
  });

  it('reads Trojan links with TLS by default', () => {
    expect(preview('trojan://hunter2@tr.example.com:443?sni=tr.example.com#Trojan')).toEqual({
      protocol: 'trojan',
      host: 'tr.example.com',
      port: 443,
      detail: 'TLS',
      name: 'Trojan',
      hasCredentials: false,
      insecure: false,
    });
    expect(preview('trojan://hunter2@tr.example.com:443?type=ws&path=%2Ft').detail).toBe(
      'WebSocket · TLS',
    );
  });

  it('reads Shadowsocks links in SIP002 and legacy form', () => {
    expect(
      preview(`ss://${base64url('aes-256-gcm:pass-word')}@ss.example.net:8388#SS%20one`),
    ).toEqual({
      protocol: 'shadowsocks',
      host: 'ss.example.net',
      port: 8388,
      detail: 'aes-256-gcm',
      name: 'SS one',
      hasCredentials: false,
      insecure: false,
    });
    const key = encodeURIComponent('YctPZ6U7xPPcU+gp3u+0tx==');
    expect(
      preview(`ss://2022-blake3-aes-128-gcm:${key}@ss.example.net:443/?plugin=`),
    ).toMatchObject({ detail: '2022-blake3-aes-128-gcm', name: null });
    expect(
      preview(`ss://${base64('chacha20-ietf-poly1305:pw@198.51.100.9:8388')}#Legacy`),
    ).toMatchObject({
      host: '198.51.100.9',
      port: 8388,
      detail: 'chacha20-ietf-poly1305',
      name: 'Legacy',
    });
  });

  it('reads Hysteria 2 links', () => {
    expect(preview(MOCK_LINKS.osaka)).toEqual({
      protocol: 'hysteria2',
      host: 'osaka-home.example.org',
      port: 8443,
      detail: 'QUIC · Salamander',
      name: 'Osaka Home',
      hasCredentials: false,
      insecure: false,
    });
    expect(preview('hysteria2://auth@hy.example.com:443?sni=hy.example.com')).toMatchObject({
      protocol: 'hysteria2',
      detail: 'QUIC',
      name: null,
    });
  });

  it('reads the transports Xray adds: XHTTP and mKCP', () => {
    expect(preview(`vless://${UUID}@x.example.com:443?type=xhttp&security=reality`)).toMatchObject({
      detail: 'XHTTP · REALITY',
    });
    const kcp = { add: 'k.example.com', port: '443', id: UUID, net: 'kcp' };
    expect(preview(`vmess://${base64(JSON.stringify(kcp))}`).detail).toBe('mKCP');
  });

  it('reads SOCKS5 links and plain addresses, credentials included', () => {
    expect(parseMockLink('socks5://demo:s3cret@tokyo1.example.net:1080#Tokyo')).toEqual({
      preview: {
        protocol: 'socks5',
        host: 'tokyo1.example.net',
        port: 1080,
        detail: null,
        name: 'Tokyo',
        hasCredentials: true,
        insecure: false,
      },
      credentials: { username: 'demo', password: 's3cret' },
    });
    expect(parseMockLink('socks5h://203.0.113.7:9050/')).toMatchObject({
      preview: { host: '203.0.113.7', port: 9050, hasCredentials: false },
      credentials: null,
    });
    expect(parseMockLink(`socks://${base64('u:p')}@s.example.com:1080`).credentials).toEqual({
      username: 'u',
      password: 'p',
    });
    expect(parseMockLink('me:p%40ss@proxy.example.com:443').credentials).toEqual({
      username: 'me',
      password: 'p@ss',
    });
    expect(parseMockLink('198.51.100.24:1080:zoe:pa:ss')).toMatchObject({
      preview: { protocol: 'socks5', host: '198.51.100.24', port: 1080, hasCredentials: true },
      credentials: { username: 'zoe', password: 'pa:ss' },
    });
    expect(preview('[2001:db8::1]:1080')).toMatchObject({ host: '2001:db8::1', port: 1080 });
  });

  it('reads HTTP proxies, keeping their credentials to the core', () => {
    expect(parseMockLink('http://u:p@hp.example.com:8080')).toEqual({
      preview: {
        protocol: 'http',
        host: 'hp.example.com',
        port: 8080,
        detail: null,
        name: null,
        hasCredentials: false,
        insecure: false,
      },
      credentials: null,
    });
    expect(preview('https://hp.example.com')).toMatchObject({ port: 443, detail: 'TLS' });
  });

  it('reads IPv6 servers in brackets', () => {
    expect(preview(`vless://${UUID}@[2001:DB8::1]:443?security=tls#v6`)).toMatchObject({
      host: '2001:db8::1',
      port: 443,
      detail: 'TLS',
    });
  });

  it('reads Xray JSON: one outbound, or the one tagged "proxy"', () => {
    const vless = {
      protocol: 'vless',
      settings: {
        vnext: [
          {
            address: 'j.example.com',
            port: 443,
            users: [{ id: UUID, flow: 'xtls-rprx-vision', encryption: 'none' }],
          },
        ],
      },
      streamSettings: { network: 'tcp', security: 'reality', realitySettings: { publicKey: 'pk' } },
    };
    expect(preview(JSON.stringify(vless))).toEqual({
      protocol: 'vless',
      host: 'j.example.com',
      port: 443,
      detail: 'REALITY · Vision',
      name: null,
      hasCredentials: false,
      insecure: false,
    });
    const outbounds = {
      outbounds: [
        { ...vless, tag: 'other' },
        {
          protocol: 'trojan',
          tag: 'proxy',
          settings: { servers: [{ address: 't.example.com', port: 8443, password: 'pw' }] },
          streamSettings: { network: 'ws', security: 'tls', wsSettings: { path: '/t' } },
        },
      ],
    };
    expect(preview(JSON.stringify(outbounds))).toMatchObject({
      protocol: 'trojan',
      port: 8443,
      detail: 'WebSocket · TLS',
    });
    const wireguard = {
      protocol: 'wireguard',
      settings: {
        secretKey: 'priv',
        peers: [{ endpoint: 'wg.example.net:51820', publicKey: 'pub' }],
      },
    };
    expect(preview(JSON.stringify(wireguard))).toMatchObject({
      protocol: 'wireguard',
      host: 'wg.example.net',
      port: 51820,
      detail: null,
    });
    const shadowsocks = {
      protocol: 'shadowsocks',
      settings: {
        servers: [
          {
            address: 'ss.example.com',
            port: 8388,
            method: '2022-blake3-aes-128-gcm',
            password: 'x',
          },
        ],
      },
    };
    expect(preview(JSON.stringify(shadowsocks)).detail).toBe('2022-blake3-aes-128-gcm');
    const socks = {
      protocol: 'socks',
      settings: {
        servers: [{ address: 's.example.com', port: 1080, users: [{ user: 'a', pass: 'b' }] }],
      },
    };
    expect(parseMockLink(JSON.stringify(socks))).toMatchObject({
      preview: { protocol: 'socks5', hasCredentials: true },
      credentials: { username: 'a', password: 'b' },
    });
  });

  it('reads a WireGuard configuration file', () => {
    const file = [
      '[Interface]',
      'PrivateKey = cHJpdmF0ZS1rZXktZm9yLXRoZS1tb2NrLW9ubHk=',
      'Address = 10.0.0.2/32',
      '',
      '[Peer]',
      'PublicKey = cHVibGljLWtleS1mb3ItdGhlLW1vY2stb25seQ==',
      'Endpoint = wg.example.net:51820',
      'AllowedIPs = 0.0.0.0/0',
    ].join('\n');
    expect(preview(file)).toEqual({
      protocol: 'wireguard',
      host: 'wg.example.net',
      port: 51820,
      detail: null,
      name: null,
      hasCredentials: false,
      insecure: false,
    });
  });

  it('parses hosts that only fail when tested', () => {
    expect(preview(`vless://${UUID}@offline.example.net:443?security=tls`).host).toBe(
      'offline.example.net',
    );
  });

  it('refuses what the daemon refuses, with its messages', () => {
    expect(refusal('   ')).toBe('the proxy link is empty');
    expect(refusal(`trojan://${'x'.repeat(16 * 1024)}@t.example.com:443`)).toBe(
      'the proxy link is too long',
    );
    expect(refusal('naive+https://u:p@n.example.com:443')).toBe(
      'this kind of proxy link is not supported: naive+https',
    );
    // Protocols the proxy engine doesn’t run are refused.
    for (const scheme of ['tuic', 'anytls', 'hysteria', 'ssh']) {
      expect(refusal(`${scheme}://pw@x.example.com:443`)).toBe(
        `this kind of proxy link is not supported: ${scheme}`,
      );
    }
    expect(refusal(`vless://${UUID}@x.example.com:443?type=quic&security=tls`)).toBe(
      'the proxy link has an unsupported setting: quic',
    );
    expect(refusal(`vless://${UUID}@x.example.com:70000`)).toBe(
      'the proxy server port is not valid',
    );
    expect(refusal(`vless://${UUID}@x.example.com:0`)).toBe('the proxy server port is not valid');
    expect(refusal(`vless://${UUID}@x.example.com`)).toBe('the proxy link is missing: port');
    expect(refusal(`vless://${UUID}@bad_host.example:443`)).toBe(
      'the proxy server address is not valid',
    );
    expect(refusal('vless://x.example.com:443')).toBe('the proxy link is missing: user ID');
    expect(refusal('garbage')).toBe('the proxy link could not be read');
    expect(refusal('two words')).toBe('the proxy link could not be read');
    expect(refusal('vmess://not-base64!')).toBe('the proxy link could not be read');
    expect(refusal('{"protocol":')).toBe('the proxy link could not be read');
    expect(refusal('{"protocol":"freedom"}')).toBe(
      'the Xray configuration is not allowed: freedom',
    );
    expect(
      refusal('{"outbounds":[{"protocol":"vless","tag":"proxy"},{"protocol":"blackhole"}]}'),
    ).toBe('the Xray configuration is not allowed: blackhole');
    expect(refusal('{"protocol":"vless"}')).toBe('the proxy link is missing: settings');
  });

  it('never repeats a link’s secrets in a preview or a refusal', () => {
    const secrets = [UUID, 'Zm9yLXRoZS1tb2NrLW9ubHktbm90LWEtcmVhbC1rZXk', 'mock-obfs-not-real'];
    const shown = JSON.stringify([
      preview(MOCK_LINKS.singapore),
      preview(MOCK_LINKS.osaka),
      preview(`vless://${UUID}@x.example.com:443?security=tls`),
    ]);
    for (const secret of secrets) expect(shown).not.toContain(secret);

    // A password where the cipher belongs is refused without being repeated.
    const swapped = refusal(`ss://${base64url('hunter2-secret:aes-256-gcm')}@s.example.com:8388`);
    expect(swapped).toBe('the proxy link has an unsupported setting: method');
    const odd = refusal(`vless://${UUID}@x.example.com:443?type=${UUID}`);
    expect(odd).toBe('the proxy link has an unsupported setting: type');
    for (const message of [swapped, odd]) {
      expect(message).not.toContain('hunter2');
      expect(message).not.toContain(UUID);
    }
  });
});

// ── Through the mock daemon ──

let connection: MockConnection | null = null;

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  connection?.dispose();
  connection = null;
  vi.useRealTimers();
});

/** Lets a call's simulated delays pass, keeping its outcome. */
async function settle<T>(call: Promise<T>): Promise<T> {
  const outcome = call.then(
    (value) => ({ value }),
    (error: unknown) => ({ error }),
  );
  await vi.advanceTimersByTimeAsync(3000);
  const result = await outcome;
  if ('error' in result) throw result.error;
  return result.value;
}

async function failure(call: Promise<unknown>): Promise<ApiError> {
  try {
    await settle(call);
  } catch (error) {
    return toApiError(error);
  }
  throw new Error('the call succeeded');
}

function connect() {
  connection = createMockConnection({ live: false, latency: 0 });
  return connection.client;
}

const EDGE_LINK = `vless://${UUID}@edge.example.com:8443?type=ws&security=tls#Edge`;

describe('the mock daemon’s proxy links', () => {
  it('lists the seeded VLESS and Hysteria 2 proxies next to the SOCKS5 ones', async () => {
    const client = connect();
    const proxies = await settle(client.call('proxy.list', null));
    const byId = (id: string) => proxies.find((proxy) => proxy.id === id);
    expect(byId(ids.singapore)).toMatchObject({
      name: 'Singapore',
      protocol: 'vless',
      host: 'sg.example.net',
      port: 443,
      detail: 'REALITY · Vision',
      hasCredentials: false,
    });
    expect(byId(ids.osaka)).toMatchObject({
      name: 'Osaka Home',
      protocol: 'hysteria2',
      host: 'osaka-home.example.org',
      port: 8443,
      detail: 'QUIC · Salamander',
      hasCredentials: false,
    });
    for (const id of [ids.tokyo, ids.taipei, ids.seoul]) {
      expect(byId(id)).toMatchObject({
        protocol: 'socks5',
        port: 1080,
        detail: null,
        hasCredentials: true,
      });
    }
  });

  it('previews a link, and refuses an unreadable one as proxy_link_invalid', async () => {
    const client = connect();
    expect(await settle(client.call('proxy.parseLink', { link: EDGE_LINK }))).toEqual({
      protocol: 'vless',
      host: 'edge.example.com',
      port: 8443,
      detail: 'WebSocket · TLS',
      name: 'Edge',
      hasCredentials: false,
      insecure: false,
    });
    const error = await failure(client.call('proxy.parseLink', { link: 'foo://bar' }));
    expect(error).toEqual({
      code: 'proxy_link_invalid',
      message: 'this kind of proxy link is not supported: foo',
    });
  });

  it('creates a proxy from a link, and refuses a link mixed with an address', async () => {
    const client = connect();
    const created = await settle(
      client.call('proxy.create', {
        name: 'Edge',
        host: '',
        port: 0,
        credentials: null,
        link: EDGE_LINK,
      }),
    );
    expect(created).toMatchObject({
      name: 'Edge',
      protocol: 'vless',
      host: 'edge.example.com',
      port: 8443,
      detail: 'WebSocket · TLS',
      hasCredentials: false,
    });
    const listed = await settle(client.call('proxy.list', null));
    expect(listed.find((proxy) => proxy.id === created.id)).toEqual(created);

    const socks = await settle(
      client.call('proxy.create', {
        name: 'Linked SOCKS',
        host: '',
        port: 0,
        credentials: null,
        link: 'socks5://demo:pw@s.example.com:1080',
      }),
    );
    expect(socks).toMatchObject({ protocol: 'socks5', detail: null, hasCredentials: true });

    const mixed = await failure(
      client.call('proxy.create', {
        name: 'Mixed',
        host: 'edge.example.com',
        port: 8443,
        credentials: null,
        link: EDGE_LINK,
      }),
    );
    expect(mixed.code).toBe('invalid_request');
    const unreadable = await failure(
      client.call('proxy.create', { name: 'Bad', host: '', port: 0, credentials: null, link: 'x' }),
    );
    expect(unreadable.code).toBe('proxy_link_invalid');
    const names = (await settle(client.call('proxy.list', null))).map((proxy) => proxy.name);
    expect(names).not.toContain('Mixed');
    expect(names).not.toContain('Bad');
  });

  it('keeps plain SOCKS5 proxies as they were', async () => {
    const client = connect();
    const created = await settle(
      client.call('proxy.create', {
        name: 'Plain',
        host: 'plain.example.com',
        port: 1080,
        credentials: { username: 'u', password: 'p' },
      }),
    );
    expect(created).toMatchObject({ protocol: 'socks5', detail: null, hasCredentials: true });
  });

  it('replaces a proxy from a new link, keeps its kind on a rename, and switches back by hand', async () => {
    const client = connect();
    const events: string[] = [];
    client.subscribe((event) => {
      if (event.event === 'proxy.changed') events.push(event.data.id);
    });
    const linked = await settle(
      client.call('proxy.update', { id: ids.tokyo, patch: { link: EDGE_LINK } }),
    );
    expect(linked).toMatchObject({
      name: 'Tokyo 1',
      protocol: 'vless',
      host: 'edge.example.com',
      port: 8443,
      detail: 'WebSocket · TLS',
      hasCredentials: false,
    });
    expect(events).toContain(ids.tokyo);

    const renamed = await settle(
      client.call('proxy.update', { id: ids.singapore, patch: { name: 'Singapore 2' } }),
    );
    expect(renamed).toMatchObject({ protocol: 'vless', detail: 'REALITY · Vision' });

    const socks = await settle(
      client.call('proxy.update', {
        id: ids.singapore,
        patch: { host: 'sg-socks.example.net', port: 1080 },
        credentials: { set: { username: 'u', password: 'p' } },
      }),
    );
    expect(socks).toMatchObject({ protocol: 'socks5', detail: null, hasCredentials: true });

    const mixed = await failure(
      client.call('proxy.update', { id: ids.osaka, patch: { link: EDGE_LINK, port: 1 } }),
    );
    expect(mixed.code).toBe('invalid_request');
    const unchanged = (await settle(client.call('proxy.list', null))).find(
      (proxy) => proxy.id === ids.osaka,
    );
    expect(unchanged?.protocol).toBe('hysteria2');
  });

  it('tests a proxy whose new link points at a server that never answers', async () => {
    const client = connect();
    await settle(
      client.call('proxy.update', {
        id: ids.osaka,
        patch: { link: 'hy2://auth@unreachable.example.org:443#Gone' },
      }),
    );
    const error = await failure(client.call('proxy.test', { id: ids.osaka }));
    expect(error).toMatchObject({ code: 'proxy_unreachable', params: { proxy: 'Osaka Home' } });
  });

  it('tests a link before it is saved', async () => {
    const client = connect();
    const check = await settle(
      client.call('proxy.testDraft', {
        host: '',
        port: 0,
        credentials: null,
        link: MOCK_LINKS.singapore,
      }),
    );
    expect(check.country).toBe('SG');

    const error = await failure(
      client.call('proxy.testDraft', {
        host: '',
        port: 0,
        credentials: null,
        link: `vless://${UUID}@offline.example.net:443?security=tls`,
      }),
    );
    expect(error).toMatchObject({
      code: 'proxy_unreachable',
      params: { proxy: 'offline.example.net:443' },
    });
    expect(error.message).not.toContain(UUID);

    const invalid = await failure(
      client.call('proxy.testDraft', { host: '', port: 0, credentials: null, link: 'ftp://x' }),
    );
    expect(invalid.code).toBe('proxy_link_invalid');
  });
});
