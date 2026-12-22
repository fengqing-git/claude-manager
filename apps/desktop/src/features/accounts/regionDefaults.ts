// "依代理伺服器位置設定": the time zone and locale an account gets when it follows the
// region of its proxy's exit IP. The exit's own IANA zone comes first; a country alone stands
// in for it. This computer's zone is never one of them: it would tell where the person is.

/** Countries where nearly everyone lives in one time zone, by the names Linux has. */
const TIMEZONE_BY_REGION: Record<string, string> = {
  AR: 'America/Argentina/Buenos_Aires',
  CL: 'America/Santiago',
  CN: 'Asia/Shanghai',
  CY: 'Asia/Nicosia',
  DE: 'Europe/Berlin',
  EC: 'America/Guayaquil',
  ER: 'Africa/Asmara',
  ES: 'Europe/Madrid',
  FO: 'Atlantic/Faroe',
  FR: 'Europe/Paris',
  GB: 'Europe/London',
  GL: 'America/Nuuk',
  HK: 'Asia/Hong_Kong',
  IN: 'Asia/Kolkata',
  JP: 'Asia/Tokyo',
  KR: 'Asia/Seoul',
  KZ: 'Asia/Almaty',
  MM: 'Asia/Yangon',
  MY: 'Asia/Kuala_Lumpur',
  NL: 'Europe/Amsterdam',
  NP: 'Asia/Kathmandu',
  NZ: 'Pacific/Auckland',
  PG: 'Pacific/Port_Moresby',
  PS: 'Asia/Gaza',
  PT: 'Europe/Lisbon',
  SG: 'Asia/Singapore',
  TH: 'Asia/Bangkok',
  TW: 'Asia/Taipei',
  UA: 'Europe/Kyiv',
  UZ: 'Asia/Tashkent',
  VN: 'Asia/Ho_Chi_Minh',
};

/** Countries spread over several: where most people live, a guess until the exit's is known. */
const MAIN_TIMEZONE_BY_REGION: Record<string, string> = {
  AU: 'Australia/Sydney',
  BR: 'America/Sao_Paulo',
  CA: 'America/Toronto',
  CD: 'Africa/Kinshasa',
  ID: 'Asia/Jakarta',
  MN: 'Asia/Ulaanbaatar',
  MX: 'America/Mexico_City',
  RU: 'Europe/Moscow',
  US: 'America/New_York',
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

/** The language of an account whose proxy comes out in a country not listed above. */
export const DEFAULT_LOCALE = 'en_US.UTF-8';

export function isTimezone(timezone: string): boolean {
  try {
    new Intl.DateTimeFormat('en', { timeZone: timezone });
    return true;
  } catch {
    return false;
  }
}

/** Engines still list these places by an old name; Linux has them by the one of today. */
const TODAYS_NAME: Record<string, string> = {
  'America/Buenos_Aires': 'America/Argentina/Buenos_Aires',
  'America/Catamarca': 'America/Argentina/Catamarca',
  'America/Coral_Harbour': 'America/Atikokan',
  'America/Cordoba': 'America/Argentina/Cordoba',
  'America/Godthab': 'America/Nuuk',
  'America/Indianapolis': 'America/Indiana/Indianapolis',
  'America/Jujuy': 'America/Argentina/Jujuy',
  'America/Louisville': 'America/Kentucky/Louisville',
  'America/Mendoza': 'America/Argentina/Mendoza',
  'Europe/Kiev': 'Europe/Kyiv',
  'Pacific/Enderbury': 'Pacific/Kanton',
  'Pacific/Ponape': 'Pacific/Pohnpei',
  'Pacific/Truk': 'Pacific/Chuuk',
};

function todaysName(timezone: string): string {
  return TODAYS_NAME[timezone] ?? timezone;
}

/** Every time zone of a country, by names the web view may spell the old way. */
function timezonesOf(region: string): readonly string[] {
  try {
    const place = new Intl.Locale(`und-${region}`) as Intl.Locale & {
      getTimeZones?: () => string[] | undefined;
      timeZones?: string[];
    };
    return place.getTimeZones?.() ?? place.timeZones ?? [];
  } catch {
    return [];
  }
}

/** By the place, never by "Eastern Time", which Toronto and New York share. */
function isTimezoneOf(region: string, timezone: string): boolean {
  return timezonesOf(region).some((zone) => todaysName(zone) === todaysName(timezone));
}

export interface RegionTimezone {
  timezone: string;
  /** The country has several, and this is only the one most people there have. */
  isGuess: boolean;
}

/** The time zone of a country, when only the country is known. */
export function usualTimezone(region: string): RegionTimezone | null {
  const code = region.toUpperCase();
  const usual = TIMEZONE_BY_REGION[code];
  if (usual) return { timezone: usual, isGuess: false };
  const main = MAIN_TIMEZONE_BY_REGION[code];
  if (main) return { timezone: main, isGuess: true };
  const [only, ...others] = timezonesOf(code);
  return only && others.length === 0 ? { timezone: only, isGuess: false } : null;
}

/**
 * The time zone for an account in `region`: the exit's own, else the one the account has while
 * that is one of the country's, else the country's.
 */
export function timezoneForRegion(
  region: string | null,
  current: string,
  timezone?: string | null,
): string {
  // An external source may give an unknown identifier.
  if (timezone && isTimezone(timezone)) return timezone;
  if (!region || isTimezoneOf(region.toUpperCase(), current)) return current;
  return usualTimezone(region)?.timezone ?? current;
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

/** A zone as people read it: "America/New York". */
export function timezoneLabel(timezone: string): string {
  return timezone.replaceAll('_', ' ');
}

/**
 * All IANA time zones the engine knows, for the time zone picker, and the `current` one: on Windows
 * the engine lists some places by an old name only, such as Asia/Calcutta for Asia/Kolkata.
 */
export function allTimezones(current: string | null = null): string[] {
  const zones = Intl.supportedValuesOf?.('timeZone') ?? [];
  const wanted = current === null ? ['UTC'] : [current, 'UTC'];
  const missing = new Set(wanted.filter((zone) => !zones.includes(zone)));
  return [...missing, ...zones];
}
