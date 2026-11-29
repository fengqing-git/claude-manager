import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { leftOutText } from './leftOutText';

const t = i18n.getFixedT('zh-TW');

describe('leftOutText', () => {
  it('says nothing when the copy kept every sign-in', () => {
    expect(leftOutText({ kinds: [], sites: [] }, t)).toBeNull();
    expect(leftOutText(undefined, t)).toBeNull();
  });

  it('names the sites to sign in to again', () => {
    expect(
      leftOutText({ kinds: ['device_session'], sites: ['google.com', 'youtube.com'] }, t),
    ).toBe(
      '以下網站的登入綁定這台電腦，沒有放進副本，在新電腦上要重新登入：google.com、youtube.com',
    );
  });

  it('shortens a long list and still speaks when no site is known', () => {
    const sites = Array.from({ length: 9 }, (_, n) => `s${n}.example`);
    expect(leftOutText({ kinds: ['device_session'], sites }, t)).toMatch(
      /s5\.example，另有 3 個網站$/,
    );
    expect(leftOutText({ kinds: ['passkeys'], sites: [] }, t)).toBe(
      '部分網站的登入綁定這台電腦，沒有放進副本，在新電腦上要重新登入這些網站。',
    );
  });
});
