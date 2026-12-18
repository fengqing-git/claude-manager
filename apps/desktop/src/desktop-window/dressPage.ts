import { i18n, languageTag } from '@/i18n';
import type { PageLanguage, Platform } from './protocol';

/** What the app's own components go by, in a page that otherwise shows Linux's pixels alone. */
export function dressPage(language: PageLanguage, platform: Platform): void {
  void i18n.changeLanguage(language);
  const root = document.documentElement;
  root.lang = languageTag(language);
  root.dataset.platform = platform === 'windows' ? 'windows' : 'mac';
}
