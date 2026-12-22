import { describe, expect, it } from 'vitest';
import { cityLabel, timezoneCity } from './cityNames';

describe('the city a time zone is named after', () => {
  it('reads in the interface’s language', () => {
    expect(timezoneCity('Asia/Tokyo', 'zh-CN')).toBe('东京');
    expect(timezoneCity('America/New_York', 'ja')).toBe('ニューヨーク');
    expect(timezoneCity('America/Argentina/Buenos_Aires', 'zh-TW')).toBe('布宜諾斯艾利斯');
    expect(timezoneCity('America/Argentina/Buenos_Aires', 'en')).toBe('Buenos Aires');
  });

  it('keeps a name nobody translated apart from the characters around it', () => {
    expect(timezoneCity('America/Boise', 'zh-TW')).toBe(' Boise ');
    expect(timezoneCity('America/Boise', 'en')).toBe('Boise');
    // Beside other words of its own, as in the proxy's details, it needs none.
    expect(cityLabel('Boise', 'zh-TW')).toBe('Boise');
  });
});
