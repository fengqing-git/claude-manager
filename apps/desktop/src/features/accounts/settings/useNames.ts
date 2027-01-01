import type { TFunction } from 'i18next';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';

/** Puts names together as a sentence has them: 「Claude 和 Codex」, and an only one as it is. */
export function joinNames(t: TFunction, names: readonly string[]): string {
  const last = names.at(-1) ?? '';
  const others = names.slice(0, -1).join(currentLanguage() === 'en' ? ', ' : '、');
  return others ? t('accountSettings.names', { names: others, last }) : last;
}

export function useNames(): (names: readonly string[]) => string {
  const { t } = useTranslation();
  return (names) => joinNames(t, names);
}
