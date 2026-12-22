import i18next from 'i18next';
import ICU from 'i18next-icu';
import { initReactI18next } from 'react-i18next';
import type { Language } from '@/ipc/types';
import { DEFAULT_LANGUAGE, LANGUAGES, toLanguage } from './language';
import { resources } from './resources';

export * from './language';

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

export function currentLanguage(): Language {
  return toLanguage(i18n.language);
}
