import { describe, expect, it } from 'vitest';
import { parseProxyInput } from './parseProxyInput';
import { looksLikeProxyLink } from './proxyLink';

describe('parseProxyInput', () => {
  it('reads socks5 URLs, with or without credentials', () => {
    expect(parseProxyInput('socks5://demo:s3cret@tokyo1.example.net:1080')).toEqual({
      host: 'tokyo1.example.net',
      port: 1080,
      username: 'demo',
      password: 's3cret',
    });
    expect(parseProxyInput('SOCKS5H://203.0.113.7:9050/')).toEqual({
      host: '203.0.113.7',
      port: 9050,
    });
    expect(parseProxyInput('socks://u:p@[2001:db8::1]:1080')).toEqual({
      host: '2001:db8::1',
      port: 1080,
      username: 'u',
      password: 'p',
    });
  });

  it('reads user:pass@host:port and decodes escaped characters', () => {
    expect(parseProxyInput('  me:p%40ss@proxy.example.com:443  ')).toEqual({
      host: 'proxy.example.com',
      port: 443,
      username: 'me',
      password: 'p@ss',
    });
    expect(parseProxyInput('me:a@b@proxy.example.com:443')).toEqual({
      host: 'proxy.example.com',
      port: 443,
      username: 'me',
      password: 'a@b',
    });
  });

  it('reads host:port:user:pass, keeping colons in the password', () => {
    expect(parseProxyInput('198.51.100.24:1080:zoe:pa:ss')).toEqual({
      host: '198.51.100.24',
      port: 1080,
      username: 'zoe',
      password: 'pa:ss',
    });
  });

  it('reads plain host:port', () => {
    expect(parseProxyInput('sg.example.net:1080')).toEqual({ host: 'sg.example.net', port: 1080 });
    expect(parseProxyInput('[::1]:1080')).toEqual({ host: '::1', port: 1080 });
  });

  it('leaves other schemes to the background service', () => {
    for (const input of [
      'http://proxy.example.com:8080',
      'vless://0192f7a0-0001-7000-8000-000000000001@sg.example.net:443?security=reality',
      'hy2://secret@hy.example.net:8443',
    ]) {
      expect(parseProxyInput(input), input).toBeNull();
      expect(looksLikeProxyLink(input), input).toBe(true);
    }
  });

  it('rejects malformed input', () => {
    for (const input of [
      '',
      'proxy.example.com',
      'proxy.example.com:0',
      'proxy.example.com:70000',
      'socks5://user@proxy.example.com:1080',
      'socks5://proxy.example.com:1080:user:pass',
      '::1:1080',
      'host:port:user',
      'a b:1080',
    ]) {
      expect(parseProxyInput(input), input).toBeNull();
    }
  });
});
