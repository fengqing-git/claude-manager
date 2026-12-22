import { describe, expect, it } from 'vitest';
import type { ErrorCode, ProxyProtocol } from '@/ipc/types';
import { ids, sampleSnapshot } from '@/test/fixtures';
import { hasOwnFront, isSavedOverUdp } from './proxyFront';
import { proxyToFix } from './proxyToFix';

const { proxies } = sampleSnapshot();

function sample(protocol: ProxyProtocol, detail: string | null) {
  const [first] = proxies;
  if (!first) throw new Error('fixture');
  return { ...first, protocol, detail };
}

describe('a saved proxy', () => {
  it('is reached over UDP by its protocol or its transport', () => {
    expect(isSavedOverUdp(sample('hysteria2', 'QUIC · Salamander'))).toBe(true);
    expect(isSavedOverUdp(sample('wireguard', null))).toBe(true);
    expect(isSavedOverUdp(sample('vmess', 'mKCP'))).toBe(true);
    expect(isSavedOverUdp(sample('vless', 'REALITY · Vision'))).toBe(false);
    expect(isSavedOverUdp(sample('socks5', null))).toBe(false);
  });

  it('is reached through its own front nodes when it was pasted with them', () => {
    const chained = sample('hysteria2', 'QUIC · chained');
    expect(hasOwnFront(chained.detail)).toBe(true);
    expect(isSavedOverUdp(chained)).toBe(false);
    expect(hasOwnFront('QUIC')).toBe(false);
    expect(hasOwnFront(null)).toBe(false);
  });
});

describe('the proxy to fix', () => {
  const fix = (code: ErrorCode, params?: Record<string, string>) =>
    proxyToFix({ code, message: 'no answer', ...(params && { params }) }, proxies)?.id;

  it('is the one on the way when that is what fails', () => {
    const params = { proxy: 'Taipei', front: 'Seoul Backup' };
    expect(fix('proxy_front_unreachable', params)).toBe(ids.seoul);
    // A front node pasted with a proxy has no name: it is fixed in that proxy's link.
    expect(fix('proxy_front_unreachable', { proxy: 'Taipei' })).toBe(ids.taipei);
  });

  it('is the one the error is about otherwise', () => {
    const params = { proxy: 'Taipei', front: 'Seoul Backup' };
    expect(fix('proxy_exit_unreachable', params)).toBe(ids.taipei);
    expect(fix('proxy_auth_failed', { proxy: 'Taipei' })).toBe(ids.taipei);
  });

  it('is unknown without a name, or for one that is not saved', () => {
    expect(fix('proxy_unreachable')).toBeUndefined();
    expect(fix('proxy_unreachable', { proxy: 'edge.example.com:1080' })).toBeUndefined();
  });
});
