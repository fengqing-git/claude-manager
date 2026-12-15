import { useEffect, useMemo, useReducer, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useUiPreferences } from '@/app/uiPreferences';
import { languageTag, resolveLanguage } from '@/i18n';
import { detectHost, isWindows } from '@/lib/platform';
import { Banner } from '@/ui/Banner';
import { type PluginFrameEnvironment, PluginFrameEnvironmentProvider } from '../environment';
import { PluginFrame } from '../PluginFrame';
import { INITIAL_STATE, type PluginWindowSource, reduceFeed } from './feed';
import styles from './PluginWindow.module.css';

type Listener = (json: string) => void;

/** Applies the app's look and language, as the shell's feed tells them, to this window. */
function useWindowAppearance(preferences: ReturnType<typeof reduceFeed>['preferences']) {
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

/**
 * A plugin's `window` page in a window of its own. It hears its plugin only through the shell,
 * which keeps the window's identity; the page in it can't name another.
 */
export function PluginWindow({ source }: { source: PluginWindowSource }) {
  const { t } = useTranslation();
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
  // Undefined until the shell first says; null once it is known not to be this window's.
  const plugin =
    state.plugin === undefined
      ? undefined
      : page && state.plugin?.slug === page.slug
        ? state.plugin
        : null;
  const placement =
    plugin?.placements.find((entry) => entry.id === page?.page && entry.place === 'window') ?? null;
  const title = placement?.title ?? plugin?.name ?? '';

  useEffect(() => {
    if (title) document.title = title;
  }, [title]);

  return (
    <div className={styles.window}>
      {!state.connected && (
        <Banner tone="warn" className={styles.banner}>
          <span className={styles.bannerTitle}>{t('pluginFrames.disconnected.title')}</span>
          <span>{t('pluginFrames.disconnected.body')}</span>
        </Banner>
      )}
      <main className={styles.content}>
        <PluginFrameEnvironmentProvider value={environment}>
          <PluginFrame
            plugin={page === null ? null : plugin === undefined || placement ? plugin : null}
            placement={placement ?? { id: page?.page ?? '', place: 'window', entry: '', title }}
            where="window"
          />
        </PluginFrameEnvironmentProvider>
      </main>
    </div>
  );
}
