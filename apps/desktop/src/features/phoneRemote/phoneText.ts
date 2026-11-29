import type { TFunction } from 'i18next';
import type { PairedPhone, PhonePlatform } from '@/ipc/types';

/** `MAX_PHONE_NAME_BYTES` in cm-proto. */
export const MAX_PHONE_NAME_BYTES = 64;

/** 「482913」 as both screens show it: 「482 913」. */
export function formatCheck(check: string): string {
  return check.length === 6 ? `${check.slice(0, 3)} ${check.slice(3)}` : check;
}

/** The code read out digit by digit, so a screen reader doesn't say a number. */
export function spokenCheck(check: string): string {
  return [...check].join(' ');
}

export function platformName(platform: PhonePlatform, t: TFunction): string {
  return t(`settings.phone.platform.${platform}`);
}

/** 「1:43」 for what is left of a QR code or a request. */
export function formatCountdown(seconds: number): string {
  const whole = Math.max(0, Math.ceil(seconds));
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, '0')}`;
}

/** Signed out first, then online, then when the server last saw it. */
export function phoneState(
  phone: PairedPhone,
  relative: (timestamp: string) => string,
  t: TFunction,
): { text: string; isProblem: boolean } {
  if (phone.isSignedOut) return { text: t('settings.phone.signedOut'), isProblem: true };
  if (phone.isOnline) return { text: t('settings.phone.online'), isProblem: false };
  return { text: relative(phone.lastSeenAt), isProblem: false };
}

export type NameProblem = 'empty' | 'tooLong' | 'control';

/** What `remote.phoneSet` would refuse with `invalid_name`, checked on the trimmed name. */
export function phoneNameProblem(name: string): NameProblem | null {
  const trimmed = name.trim();
  if (trimmed === '') return 'empty';
  if (/[\p{Cc}\p{Cf}]/u.test(trimmed)) return 'control';
  if (new TextEncoder().encode(trimmed).length > MAX_PHONE_NAME_BYTES) return 'tooLong';
  return null;
}
