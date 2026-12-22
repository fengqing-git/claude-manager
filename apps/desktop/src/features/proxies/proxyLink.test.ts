import { describe, expect, it } from 'vitest';
import {
  isLinkProxy,
  looksLikeProxyLink,
  nameFromHost,
  proxyAddress,
  suggestedName,
} from './proxyLink';

describe('looksLikeProxyLink', () => {
  it('sends share links, JSON and WireGuard files to the background service', () => {
    for (const input of [
      'vless://uuid@sg.example.net:443?security=reality#SG',
      'vmess://eyJ2IjoiMiJ9',
      '  hy2://secret@hy.example.net:8443  ',
      'http://proxy.example.com:8080',
      'socks://dXNlcjpwYXNz@host.example:1080',
      '{"protocol":"vless","settings":{"address":"sg.example.net","port":443}}',
      '[Interface]\nPrivateKey = …',
    ]) {
      expect(looksLikeProxyLink(input), input).toBe(true);
    }
  });

  it('leaves SOCKS5 field formats and other text alone', () => {
    for (const input of ['', 'proxy.example.com:1080', 'me:pw@proxy.example.com:1080', 'hello']) {
      expect(looksLikeProxyLink(input), input).toBe(false);
    }
  });
});

describe('isLinkProxy', () => {
  it('counts every protocol but SOCKS5, and SOCKS5 behind a front node', () => {
    expect(isLinkProxy({ protocol: 'vless', detail: 'REALITY · Vision' })).toBe(true);
    expect(isLinkProxy({ protocol: 'wireguard', detail: null })).toBe(true);
    expect(isLinkProxy({ protocol: 'socks5', detail: 'chained' })).toBe(true);
    expect(isLinkProxy({ protocol: 'socks5', detail: 'TLS · chained' })).toBe(true);
    expect(isLinkProxy({ protocol: 'socks5', detail: null })).toBe(false);
  });
});

describe('suggestedName', () => {
  it('uses the link’s own name, tidied to what a proxy name allows', () => {
    expect(suggestedName({ name: '  🇸🇬 Singapore\tREALITY ', host: 'sg.example.net' })).toBe(
      '🇸🇬 Singapore REALITY',
    );
    const long = 'Tokyo — a very long node name from a subscription list';
    const name = suggestedName({ name: long, host: 'jp.example.net' });
    expect([...name]).toHaveLength(40);
    expect(long.startsWith(name)).toBe(true);
  });

  it('falls back to the server when the link has no usable name', () => {
    expect(suggestedName({ name: null, host: 'sg.example.net' })).toBe('sg');
    expect(suggestedName({ name: '   ', host: 'sg.example.net' })).toBe('sg');
    expect(
      suggestedName({ name: '0192f7a0-0001-7000-8000-000000000001', host: 'sg.example.net' }),
    ).toBe('sg');
    expect(nameFromHost('203.0.113.7')).toBe('203.0.113.7');
    expect(nameFromHost('2001:db8::1')).toBe('2001:db8::1');
  });
});

describe('proxyAddress', () => {
  it('brackets IPv6 addresses', () => {
    expect(proxyAddress('sg.example.net', 443)).toBe('sg.example.net:443');
    expect(proxyAddress('2001:db8::1', 443)).toBe('[2001:db8::1]:443');
  });
});
