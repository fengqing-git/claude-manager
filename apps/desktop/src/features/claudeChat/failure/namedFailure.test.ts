import { describe, expect, it } from 'vitest';
import type { ChatItem } from '../chatModel';
import { namedFailure } from './namedFailure';

type Notice = Extract<ChatItem, { kind: 'notice' }>;
const notice = (params?: Record<string, string>, code: Notice['code'] = 'turn_error'): Notice => ({
  kind: 'notice',
  id: 'e1',
  code,
  detail: '',
  ...(params ? { params } : {}),
});

describe('the cause of a failed turn as its engine names it', () => {
  it('is read with where to object and whose quota it was', () => {
    expect(namedFailure(notice({ kind: 'suspended', page: 'https://google.com/appeal' }))).toEqual({
      kind: 'suspended',
      page: 'https://google.com/appeal',
      group: null,
    });
    expect(namedFailure(notice({ kind: 'usage_limit', group: 'gemini' }))).toEqual({
      kind: 'usage_limit',
      page: null,
      group: 'gemini',
    });
  });

  it.each([
    ['nothing said', undefined],
    ['no cause named', { detail: 'x' }],
    ['one of a newer engine', { kind: 'of_tomorrow' }],
  ])('is none: %s', (_, params) => {
    expect(namedFailure(notice(params))).toBeNull();
  });

  it('is only a failed turn’s', () => {
    expect(namedFailure(notice({ kind: 'suspended' }, 'turn_interrupted'))).toBeNull();
  });

  it.each([
    'http://google.com/appeal',
    'https://example.com/appeal',
    'javascript:alert(1)',
    'file:///etc/passwd',
    'https://',
    '',
  ])('opens nothing but a secure page of Google’s: %s', (page) => {
    expect(namedFailure(notice({ kind: 'suspended', page }))?.page).toBeNull();
  });
});
