import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { languageTag, resolveLanguage } from '@/i18n';
import { usePreferences } from '@/ipc/queries';
import { detectHost, isWindows } from '@/lib/platform';
import { hasClassicScrollbars } from '@/lib/scrollbars';
import { useUiPreferences } from './uiPreferences';

/** Applies theme, transparency, language, host, and platform to the document root. */
export function useAppearance(): void {
  const { data: preferences, isError: hasNoPreferences } = usePreferences();
  const { reduceTransparency } = useUiPreferences();
  const { i18n } = useTranslation();
  // Its look and language are known before the other computer answers.
  const linked = useLinkedWindow();

  useEffect(() => {
    const root = document.documentElement;
    root.dataset.host = detectHost();
    // Windows draws no title bar: the page has caption buttons and its own scrollbars there.
    root.dataset.platform = isWindows() ? 'windows' : 'mac';
  }, []);

  const isLinked = linked !== null;
  useEffect(() => {
    document.documentElement.toggleAttribute('data-linked', isLinked);
  }, [isLinked]);

  // The system can switch to classic scrollbars at any time (a mouse plugged in), so look again
  // whenever the window comes back or changes size.
  useEffect(() => {
    const root = document.documentElement;
    const measure = () => {
      root.dataset.scrollbars = hasClassicScrollbars() ? 'classic' : 'overlay';
    };
    measure();
    window.addEventListener('focus', measure);
    window.addEventListener('resize', measure);
    return () => {
      window.removeEventListener('focus', measure);
      window.removeEventListener('resize', measure);
    };
  }, []);

  const appearance = preferences?.appearance ?? linked?.appearance ?? 'system';
  useEffect(() => {
    const root = document.documentElement;
    if (appearance === 'system') delete root.dataset.theme;
    else root.dataset.theme = appearance;
  }, [appearance]);

  useEffect(() => {
    const root = document.documentElement;
    if (reduceTransparency) root.dataset.transparency = 'reduced';
    else delete root.dataset.transparency;
  }, [reduceTransparency]);

  // Without the background service (the startup error screen), the system's language.
  const languagePreference =
    preferences?.language ?? linked?.language ?? (hasNoPreferences ? 'system' : undefined);
  useEffect(() => {
    if (!languagePreference) return;
    const language = resolveLanguage(languagePreference, navigator.languages);
    if (i18n.language !== language) void i18n.changeLanguage(language);
    document.documentElement.lang = languageTag(language);
  }, [languagePreference, i18n]);
}
