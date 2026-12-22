import type { PageLanguage } from '../protocol';

/** What pressing the button does. */
export interface SoundWords {
  mute: string;
  unmute: string;
}

type Catalog = { default: { desktopApp: { sound: SoundWords } } };

const CATALOGS: Record<PageLanguage, () => Promise<Catalog>> = {
  'zh-CN': () => import('@/i18n/locales/zh-CN/desktopApp.json'),
  'zh-TW': () => import('@/i18n/locales/zh-TW/desktopApp.json'),
  ja: () => import('@/i18n/locales/ja/desktopApp.json'),
  en: () => import('@/i18n/locales/en/desktopApp.json'),
};

/** The button's words alone: the page needs none of the app's others until the app's parts come. */
export async function loadSoundWords(language: PageLanguage): Promise<SoundWords> {
  return (await CATALOGS[language]()).default.desktopApp.sound;
}
