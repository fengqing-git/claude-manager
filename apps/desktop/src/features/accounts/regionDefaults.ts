// "依代理伺服器位置設定": the time zone and locale an account gets when it follows the
// region of its proxy's exit IP. Multi-zone countries require an actual IANA zone;
// without one, retain the account's current zone.

const TIMEZONE_BY_REGION: Record<string, string> = {
  CN: 'Asia/Shanghai',
  DE: 'Europe/Berlin',
  FR: 'Europe/Paris',
  GB: 'Europe/London',
  HK: 'Asia/Hong_Kong',
  IN: 'Asia/Kolkata',
  JP: 'Asia/Tokyo',
  KR: 'Asia/Seoul',
  NL: 'Europe/Amsterdam',
  SG: 'Asia/Singapore',
  TH: 'Asia/Bangkok',
  TW: 'Asia/Taipei',
  VN: 'Asia/Ho_Chi_Minh',
};

const LOCALE_BY_REGION: Record<string, string> = {
  AU: 'en_AU.UTF-8',
  CA: 'en_CA.UTF-8',
  CN: 'zh_CN.UTF-8',
  DE: 'de_DE.UTF-8',
  FR: 'fr_FR.UTF-8',
  GB: 'en_GB.UTF-8',
  HK: 'zh_HK.UTF-8',
  IN: 'en_IN.UTF-8',
  JP: 'ja_JP.UTF-8',
  KR: 'ko_KR.UTF-8',
  NL: 'nl_NL.UTF-8',
  SG: 'en_SG.UTF-8',
  TH: 'th_TH.UTF-8',
  TW: 'zh_TW.UTF-8',
  US: 'en_US.UTF-8',
  VN: 'vi_VN.UTF-8',
};

export function timezoneForRegion(
  region: string | null,
  fallback: string,
  timezone?: string | null,
): string {
  if (timezone) {
    try {
      new Intl.DateTimeFormat('en', { timeZone: timezone });
      return timezone;
    } catch {
      // Keep the account's zone when an external source gives an unknown identifier.
    }
  }
  return (region && TIMEZONE_BY_REGION[region.toUpperCase()]) ?? fallback;
}

export function localeForRegion(region: string | null, fallback: string): string {
  return (region && LOCALE_BY_REGION[region.toUpperCase()]) ?? fallback;
}

/** Locales offered in account settings, in the order people most likely want them. */
export const COMMON_LOCALES = [
  'zh_TW.UTF-8',
  'en_US.UTF-8',
  'ja_JP.UTF-8',
  'ko_KR.UTF-8',
  'zh_HK.UTF-8',
  'zh_CN.UTF-8',
  'en_GB.UTF-8',
  'en_SG.UTF-8',
  'de_DE.UTF-8',
  'fr_FR.UTF-8',
  'C.UTF-8',
] as const;

/** All IANA time zones the engine knows, for the time zone picker. */
export function allTimezones(): string[] {
  const zones = Intl.supportedValuesOf?.('timeZone') ?? [];
  return zones.includes('UTC') ? zones : ['UTC', ...zones];
}

/** The Mac's own time zone; new accounts default to it, like the daemon does. */
export function systemTimezone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
}
