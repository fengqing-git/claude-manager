import type { Appearance, InstalledPlugin, LanguagePreference } from '@/ipc/types';

// What a plugin window's page hears from the shell (src-tauri plugin_ui/feed.rs): its own
// plugin's entry and messages, the colours and language, and whether the daemon is there.

export interface ShownPreferences {
  appearance: Appearance;
  language: LanguagePreference;
}

export type FeedMessage =
  | {
      kind: 'state';
      plugin: InstalledPlugin | null;
      preferences: ShownPreferences;
      connected: boolean;
    }
  | { kind: 'plugin'; plugin: InstalledPlugin | null }
  | { kind: 'preferences'; preferences: ShownPreferences }
  | { kind: 'message'; json: string }
  | { kind: 'connection'; connected: boolean };

/**
 * The window's own page; the shell named the window `plugin-<slug>:<page>` when it opened it. A
 * plugin loaded from a folder in developer mode has the slug `dev--<slug>`.
 */
export interface WindowPage {
  slug: string;
  page: string;
}

const LABEL = /^plugin-((?:dev--)?[a-z0-9]+(?:-[a-z0-9]+)*):([a-z][a-z0-9-]{0,31})$/;

export function pageOfLabel(label: string): WindowPage | null {
  const match = LABEL.exec(label);
  return match?.[1] && match[2] ? { slug: match[1], page: match[2] } : null;
}

export interface PluginWindowSource {
  page: WindowPage | null;
  /** Starts the feed; the first message is a `state`. */
  start(listener: (message: FeedMessage) => void): () => void;
  /** `plugin.uiCall` for the window's own plugin and page; the shell supplies both. */
  call(json: string): Promise<void>;
  frameUrl(slug: string, entry: string): Promise<string>;
}

export interface WindowState {
  plugin: InstalledPlugin | null | undefined;
  preferences: ShownPreferences | null;
  connected: boolean;
}

export const INITIAL_STATE: WindowState = { plugin: undefined, preferences: null, connected: true };

/** The window's state after `message`; page messages leave it as it is. */
export function reduceFeed(state: WindowState, message: FeedMessage): WindowState {
  switch (message.kind) {
    case 'state':
      return {
        plugin: message.plugin,
        preferences: message.preferences,
        connected: message.connected,
      };
    case 'plugin':
      return { ...state, plugin: message.plugin };
    case 'preferences':
      return { ...state, preferences: message.preferences };
    case 'connection':
      return { ...state, connected: message.connected };
    default:
      return state;
  }
}
