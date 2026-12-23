import type { Language } from '@/ipc/types';

/** What the website calls each language, first in every address there. */
const SITE_LANGUAGES: Record<Language, string> = {
  'zh-TW': 'zh-hant',
  'zh-CN': 'zh-hans',
  ja: 'ja',
  en: 'en',
};

/** The website's pages on writing plugins, in the language of the interface. */
export function developerDocsUrl(language: Language): string {
  return `https://cmc.moe/${SITE_LANGUAGES[language]}/developers/`;
}
