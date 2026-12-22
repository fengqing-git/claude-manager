import i18next, { type TFunction } from 'i18next';
import ICU from 'i18next-icu';
import { DEFAULT_LANGUAGE, LANGUAGES } from '@/i18n/language';
import en from '@/i18n/locales/en/notices.json';
import ja from '@/i18n/locales/ja/notices.json';
import zhCN from '@/i18n/locales/zh-CN/notices.json';
import zhTW from '@/i18n/locales/zh-TW/notices.json';
import type { Language } from '@/ipc/types';

// The window's own words and nothing of the app's other texts, which are many times its size.
const WORDS: Record<Language, typeof en> = { 'zh-TW': zhTW, 'zh-CN': zhCN, ja, en };

const resources = Object.fromEntries(
  LANGUAGES.map((language) => {
    const words = WORDS[language];
    // lib/format's relative times ask for this one by its name in the app.
    return [language, { translation: { ...words, time: { justNow: words.notices.now } } }];
  }),
);

export const words = i18next.createInstance();

void words.use(new ICU({ escapeVariables: false })).init({
  resources,
  lng: DEFAULT_LANGUAGE,
  fallbackLng: DEFAULT_LANGUAGE,
  supportedLngs: LANGUAGES,
  initAsync: false,
  returnNull: false,
  interpolation: { escapeValue: false },
  react: { useSuspense: false },
});

/** What a sentence is put together with. */
export interface Speech {
  t: TFunction;
  /** BCP 47, for times and numbers. */
  locale: string;
  now: number;
}
