import i18next from 'i18next';
import ICU from 'i18next-icu';
import { initReactI18next } from 'react-i18next';
import type { Language, LanguagePreference } from '@/ipc/types';
import { resources } from './resources';

export const LANGUAGES: readonly Language[] = ['zh-TW', 'zh-CN', 'ja', 'en'];
export const DEFAULT_LANGUAGE: Language = 'zh-TW';

export const i18n = i18next.createInstance();

void i18n
  .use(new ICU({ escapeVariables: false }))
  .use(initReactI18next)
  .init({
    resources,
    lng: DEFAULT_LANGUAGE,
    fallbackLng: DEFAULT_LANGUAGE,
    supportedLngs: LANGUAGES,
    initAsync: false,
    returnNull: false,
    interpolation: { escapeValue: false },
    react: { useSuspense: false },
  });

/** Mirrors `Language::from_locale` in cm-model: a script decides Chinese before a region. */
export function languageFromLocale(locale: string): Language {
  const [base, ...rest] = locale.toLowerCase().replaceAll('_', '-').split(/[-.@]/);
  if (base === 'ja') return 'ja';
  if (base !== 'zh') return 'en';
  if (rest.includes('hans')) return 'zh-CN';
  if (rest.includes('hant')) return 'zh-TW';
  return rest.some((part) => part === 'cn' || part === 'sg' || part === 'my') ? 'zh-CN' : 'zh-TW';
}

/** Mirrors `LanguagePreference::resolve` in cm-model: only the first system locale counts. */
export function resolveLanguage(
  preference: LanguagePreference,
  systemLocales: readonly string[],
): Language {
  if (preference !== 'system') return preference;
  const first = systemLocales[0];
  return first ? languageFromLocale(first) : 'en';
}

const TAGS: Record<Language, string> = {
  'zh-TW': 'zh-Hant-TW',
  'zh-CN': 'zh-Hans-CN',
  ja: 'ja-JP',
  en: 'en-US',
};

/** BCP 47 tag for `lang` attributes and `Intl`, so CJK text picks the language's glyphs. */
export function languageTag(language: Language): string {
  return TAGS[language];
}

/** The locale React Aria knows each language by: it would read zh-Hant-TW as zh-CN. */
export function ariaLocale(language: Language): string {
  return language === 'zh-TW' || language === 'zh-CN' ? language : TAGS[language];
}

/** The server's pages speak `zh-TW` and `en` only; same rule as the daemon's `Accept-Language`. */
export function serverLanguage(language: Language): 'zh-TW' | 'en' {
  return language === 'zh-TW' || language === 'zh-CN' ? 'zh-TW' : 'en';
}

export function isLanguage(value: string): value is Language {
  return (LANGUAGES as readonly string[]).includes(value);
}

/** The interface language an i18next language code stands for. */
export function toLanguage(code: string): Language {
  return isLanguage(code) ? code : DEFAULT_LANGUAGE;
}

export function currentLanguage(): Language {
  return toLanguage(i18n.language);
}
