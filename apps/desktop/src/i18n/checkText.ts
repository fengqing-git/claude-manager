import checksEn from '@errors/checks.en.json';
import checksJa from '@errors/checks.ja.json';
import checksWindowsEn from '@errors/checks.windows.en.json';
import checksWindowsJa from '@errors/checks.windows.ja.json';
import checksWindowsZhCN from '@errors/checks.windows.zh-CN.json';
import checksWindowsZhTW from '@errors/checks.windows.zh-TW.json';
import checksZhCN from '@errors/checks.zh-CN.json';
import checksZhTW from '@errors/checks.zh-TW.json';
import type { Check, Language } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { fillPlaceholders } from './errorText';

type Catalog = Record<string, string | undefined>;

const catalogs: Record<Language, Catalog> = {
  en: checksEn,
  'zh-TW': checksZhTW,
  'zh-CN': checksZhCN,
  ja: checksJa,
};

// The shared catalogs are worded for the Mac; on Windows these replace the entries that say so.
const windowsCatalogs: Record<Language, Catalog> = {
  en: checksWindowsEn,
  'zh-TW': checksWindowsZhTW,
  'zh-CN': checksWindowsZhCN,
  ja: checksWindowsJa,
};

/** The sentence for a doctor check, from cm-proto's shared catalog (`<id>.<outcome>`). */
export function describeCheck(check: Check, language: Language): string {
  const key = `${check.id}.${check.outcome}`;
  const template =
    (isWindows() ? windowsCatalogs[language][key] : undefined) ?? catalogs[language][key];
  return template ? fillPlaceholders(template, check.params) : `${check.id}: ${check.outcome}`;
}

export function hasCheckText(key: string, language: Language): boolean {
  return catalogs[language][key] !== undefined;
}
