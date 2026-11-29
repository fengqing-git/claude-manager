import { describe, expect, it } from 'vitest';
import { originOf, readTurnstileMessage, turnstileUrl } from './turnstile';

const SERVER = 'http://127.0.0.1:58080';
const frame = {} as Window;
const other = {} as Window;

function message(data: unknown, patch: { origin?: string; source?: Window } = {}) {
  return { data, origin: patch.origin ?? SERVER, source: patch.source ?? frame };
}

describe('the Turnstile page', () => {
  it('is loaded with the action, language, theme, and the app origin', () => {
    const url = turnstileUrl(`${SERVER}/turnstile?site=a`, SERVER, {
      action: 'register',
      lang: 'zh-TW',
      theme: 'dark',
      origin: 'tauri://localhost',
    });
    const parsed = new URL(url ?? '');
    expect(parsed.pathname).toBe('/turnstile');
    expect(Object.fromEntries(parsed.searchParams)).toEqual({
      site: 'a',
      action: 'register',
      lang: 'zh-TW',
      theme: 'dark',
      origin: 'tauri://localhost',
    });
  });

  it('is refused anywhere but the server itself', () => {
    const options = { action: 'login', lang: 'en', theme: 'light', origin: 'x' } as const;
    expect(turnstileUrl('https://evil.example/turnstile', SERVER, options)).toBeNull();
    expect(turnstileUrl('javascript:alert(1)', SERVER, options)).toBeNull();
    expect(turnstileUrl('not a url', SERVER, options)).toBeNull();
    expect(originOf('data:text/html,hi')).toBeNull();
  });

  it('is believed only from its own frame and the server origin', () => {
    const token = { type: 'cm-turnstile', token: 'abc' };
    expect(readTurnstileMessage(message(token), SERVER, frame)).toEqual({
      type: 'token',
      token: 'abc',
    });
    expect(
      readTurnstileMessage(message(token, { origin: 'http://127.0.0.1:58081' }), SERVER, frame),
    ).toBeNull();
    expect(
      readTurnstileMessage(message(token, { origin: `${SERVER}/` }), SERVER, frame),
    ).toBeNull();
    expect(readTurnstileMessage(message(token, { source: other }), SERVER, frame)).toBeNull();
    expect(readTurnstileMessage(message(token), SERVER, null)).toBeNull();
    expect(readTurnstileMessage(message(token), null, frame)).toBeNull();
  });

  it('says only what it can say, in the expected shape', () => {
    const read = (data: unknown) => readTurnstileMessage(message(data), SERVER, frame);
    expect(read({ type: 'cm-turnstile-expired' })).toEqual({ type: 'expired' });
    expect(read({ type: 'cm-turnstile-error', code: '110200' })).toEqual({
      type: 'error',
      code: '110200',
    });
    expect(read({ type: 'cm-turnstile-error', code: 5 })).toEqual({ type: 'error', code: null });
    expect(read({ type: 'cm-turnstile', token: '' })).toBeNull();
    expect(read({ type: 'cm-turnstile', token: 'x'.repeat(5000) })).toBeNull();
    expect(read({ type: 'cm-turnstile', token: 42 })).toBeNull();
    expect(read('cm-turnstile')).toBeNull();
    expect(read([{ type: 'cm-turnstile', token: 'a' }])).toBeNull();
    expect(read({ type: 'something-else' })).toBeNull();
  });
});
