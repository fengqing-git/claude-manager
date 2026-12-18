import { useEffect, useMemo, useReducer, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useUiPreferences } from '@/app/uiPreferences';
import { languageTag, resolveLanguage } from '@/i18n';
import type { InstalledPlugin, PluginGrant, PluginPlacement } from '@/ipc/types';
import { detectHost, isWindows } from '@/lib/platform';
import type { PluginFrameEnvironment } from '../environment';
import { INITIAL_STATE, type PluginWindowSource, reduceFeed, type ShownPreferences } from './feed';

type Listener = (json: string) => void;

/** Applies the app's look and language, as the shell's feed tells them, to this window. */
function useWindowAppearance(preferences: ShownPreferences | null) {
  const { i18n } = useTranslation();
  const { reduceTransparency } = useUiPreferences();
  useEffect(() => {
    const root = document.documentElement;
    root.dataset.host = detectHost();
    root.dataset.platform = isWindows() ? 'windows' : 'mac';
  }, []);
  useEffect(() => {
    const root = document.documentElement;
    if (reduceTransparency) root.dataset.transparency = 'reduced';
    else delete root.dataset.transparency;
  }, [reduceTransparency]);
  const appearance = preferences?.appearance;
  const language = preferences?.language;
  useEffect(() => {
    if (!appearance) return;
    const root = document.documentElement;
    if (appearance === 'system') delete root.dataset.theme;
    else root.dataset.theme = appearance;
  }, [appearance]);
  useEffect(() => {
    if (!language) return;
    const resolved = resolveLanguage(language, navigator.languages);
    if (i18n.language !== resolved) void i18n.changeLanguage(resolved);
    document.documentElement.lang = languageTag(resolved);
  }, [language, i18n]);
}

export interface PluginWindowView {
  /** Undefined until the shell first says; null once it is known not to be this window's. */
  plugin: InstalledPlugin | null | undefined;
  /** The window's page; a stand-in without an entry while the plugin has none of that name. */
  placement: PluginPlacement;
  /** The plugin's picture, for a window that shows it. */
  icon: string | null;
  /** Who else operates this computer now, whichever plugin they came through. */
  grant: PluginGrant | null;
  isConnected: boolean;
  environment: PluginFrameEnvironment;
}

/**
 * What a plugin's window shows. It hears its plugin only through the shell, which keeps the
 * window's identity; the page in it can't name another.
 */
export function usePluginWindow(source: PluginWindowSource): PluginWindowView {
  const [state, dispatch] = useReducer(reduceFeed, INITIAL_STATE);
  const listeners = useRef(new Set<Listener>());
  useWindowAppearance(state.preferences);

  useEffect(
    () =>
      source.start((message) => {
        if (message.kind === 'message') {
          for (const listener of listeners.current) listener(message.json);
        } else {
          dispatch(message);
        }
      }),
    [source],
  );

  const environment = useMemo<PluginFrameEnvironment>(
    () => ({
      frameUrl: (slug, entry) => source.frameUrl(slug, entry),
      call: (_plugin, _page, json) => source.call(json),
      onMessage: (_plugin, _page, listener) => {
        listeners.current.add(listener);
        return () => listeners.current.delete(listener);
      },
    }),
    [source],
  );

  const page = source.page;
  const own = page && state.plugin?.slug === page.slug ? state.plugin : null;
  const placement = own?.placements.find(
    (entry) => entry.id === page?.page && entry.place === 'window',
  );
  const title = placement?.title ?? own?.name ?? '';

  useEffect(() => {
    if (title) document.title = title;
  }, [title]);

  return {
    plugin: page && state.plugin === undefined ? undefined : placement ? own : null,
    placement: placement ?? { id: page?.page ?? '', place: 'window', entry: '', title },
    icon: state.icon,
    grant: state.grant,
    isConnected: state.connected,
    environment,
  };
}
