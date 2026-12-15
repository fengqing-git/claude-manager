import { describe, expect, it } from 'vitest';
import {
  clampHeight,
  isTooLarge,
  MAX_MESSAGE_BYTES,
  readConnect,
  readPageMessage,
  sendErrorOf,
  utf8Length,
} from './protocol';

describe('what a page sends', () => {
  it('connects only with the connect message and a numeric bridge', () => {
    expect(readConnect({ type: 'cm-plugin:connect', bridge: 1 })).toBe(1);
    expect(readConnect({ type: 'cm-plugin:connect', bridge: 2 })).toBe(2);
    for (const data of [
      null,
      'cm-plugin:connect',
      [{ type: 'cm-plugin:connect', bridge: 1 }],
      { type: 'cm-plugin:connect' },
      { type: 'cm-plugin:connect', bridge: '1' },
      { type: 'cm-plugin:connect', bridge: Number.NaN },
      { type: 'cm-plugin:port', bridge: 1 },
    ]) {
      expect(readConnect(data), JSON.stringify(data)).toBeNull();
    }
  });

  it('reads messages and heights, and nothing it does not know', () => {
    expect(readPageMessage({ type: 'message', id: 7, json: '{}' })).toEqual({
      type: 'message',
      id: 7,
      json: '{}',
    });
    expect(readPageMessage({ type: 'height', px: 412.5 })).toEqual({ type: 'height', px: 412.5 });
    for (const data of [
      undefined,
      42,
      ['message'],
      { type: 'message', id: 1 },
      { type: 'message', id: 1, json: { not: 'text' } },
      { type: 'message', id: 1.5, json: '{}' },
      { type: 'message', id: { nested: 1 }, json: '{}' },
      { type: 'message', id: 'x'.repeat(65), json: '{}' },
      { type: 'message', id: Number.MAX_SAFE_INTEGER + 2, json: '{}' },
      { type: 'height', px: Number.POSITIVE_INFINITY },
      { type: 'height', px: '300' },
      { type: 'init', page: 'forecast' },
      { type: 'call', method: 'plugin.uninstall' },
    ]) {
      expect(readPageMessage(data), JSON.stringify(data) ?? String(data)).toBeNull();
    }
  });

  it('ignores the plugin or page a message names: they are the frame’s own', () => {
    const read = readPageMessage({
      type: 'message',
      id: 'a',
      json: '{}',
      plugin: 'another-plugin',
      page: 'another-page',
      method: 'plugin.uninstall',
    });
    expect(read).toEqual({ type: 'message', id: 'a', json: '{}' });
  });

  it('reads only the top of a deeply nested message', () => {
    let deep: Record<string, unknown> = {};
    const root = deep;
    for (let level = 0; level < 100_000; level += 1) {
      const next = {};
      deep.next = next;
      deep = next;
    }
    expect(readPageMessage({ type: 'message', id: 1, json: '{}', root })).toEqual({
      type: 'message',
      id: 1,
      json: '{}',
    });
  });
});

describe('message size', () => {
  it('counts UTF-8 bytes as the daemon will', () => {
    for (const text of ['', 'abc', 'é', '天氣', '🌦️', 'a\u{10ffff}b', '\ud800', '\udc00x']) {
      expect(utf8Length(text), text).toBe(new TextEncoder().encode(text).length);
    }
  });

  it('refuses more than 1 MiB, however it is written', () => {
    expect(isTooLarge('x'.repeat(MAX_MESSAGE_BYTES))).toBe(false);
    expect(isTooLarge('x'.repeat(MAX_MESSAGE_BYTES + 1))).toBe(true);
    // Fewer characters than the limit, more bytes.
    expect(isTooLarge('天'.repeat(Math.floor(MAX_MESSAGE_BYTES / 3) + 1))).toBe(true);
  });
});

describe('heights', () => {
  it('keep settings and the toolbar within their limits, in whole pixels', () => {
    expect(clampHeight('settings', 412.4)).toBe(412);
    expect(clampHeight('settings', 10)).toBe(80);
    expect(clampHeight('settings', 99_999)).toBe(1200);
    expect(clampHeight('toolbar', 9_000)).toBe(560);
    expect(clampHeight('toolbar', -5)).toBe(80);
  });

  it('mean nothing where the page fills its place', () => {
    for (const place of ['sidebar', 'crewPanel', 'window'] as const) {
      expect(clampHeight(place, 300)).toBeNull();
    }
  });
});

describe('send errors', () => {
  it('tell the page what happened in its own words', () => {
    expect(sendErrorOf('rate_limited')).toBe('too-often');
    expect(sendErrorOf('plugin_unavailable')).toBe('not-running');
    expect(sendErrorOf('not_found')).toBe('not-running');
    expect(sendErrorOf('internal')).toBe('failed');
    expect(sendErrorOf(undefined)).toBe('failed');
  });
});
