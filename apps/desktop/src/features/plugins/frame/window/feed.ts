import type {
  Appearance,
  InstalledPlugin,
  LanguagePreference,
  PluginGrant,
  PluginImage,
} from '@/ipc/types';

// What a plugin window's page hears from the shell (src-tauri plugin_ui/feed.rs): its own
// plugin's entry and messages, the colours and language, whether the daemon is there, and who
// else operates this computer; a floating window's also the plugin's picture.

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
      /** The session under way, whichever plugin holds it; no other state of one is told. */
      grant?: PluginGrant | null;
    }
  | { kind: 'grant'; grant: PluginGrant | null }
  | { kind: 'plugin'; plugin: InstalledPlugin | null }
  | { kind: 'preferences'; preferences: ShownPreferences }
  | { kind: 'icon'; icon: PluginImage }
  | { kind: 'message'; json: string }
  | { kind: 'connection'; connected: boolean };

/**
 * The window's own page; the shell named the window `plugin-<slug>:<page>` when it opened it,
 * with `:floating-<id>` after that for a floating one, whose id is another each time it opens
 * (`labels.json`). A plugin loaded from a folder in developer mode has the slug `dev--<slug>`.
 */
export interface WindowPage {
  slug: string;
  page: string;
  isFloating: boolean;
}

const LABEL =
  /^plugin-((?:dev--)?[a-z0-9]+(?:-[a-z0-9]+)*):([a-z][a-z0-9-]{0,31})(:floating-[0-9a-f]{32})?$/;

export function pageOfLabel(label: string): WindowPage | null {
  const match = LABEL.exec(label);
  return match?.[1] && match[2]
    ? { slug: match[1], page: match[2], isFloating: match[3] !== undefined }
    : null;
}

/** What the app's own part of a floating window may do with it. */
export interface FloatingControls {
  /** The page is there: the window, hidden until now, shows. */
  ready(): void;
  /** The strip is pressed: the window follows the pointer until it is let go. */
  drag(): void;
  close(): void;
}

export interface PluginWindowSource {
  page: WindowPage | null;
  /** For the small window above all others; null for an ordinary one. */
  floating: FloatingControls | null;
  /** Starts the feed; the first message is a `state`. */
  start(listener: (message: FeedMessage) => void): () => void;
  /** `plugin.uiCall` for the window's own plugin and page; the shell supplies both. */
  call(json: string): Promise<void>;
  /** 「斷開」 on the bar of the session under way. */
  endGrant(id: string): Promise<void>;
  frameUrl(slug: string, entry: string): Promise<string>;
}

export interface WindowState {
  plugin: InstalledPlugin | null | undefined;
  preferences: ShownPreferences | null;
  connected: boolean;
  grant: PluginGrant | null;
  icon: string | null;
}

export const INITIAL_STATE: WindowState = {
  plugin: undefined,
  preferences: null,
  connected: true,
  grant: null,
  icon: null,
};

/** The window's state after `message`; page messages leave it as it is. */
export function reduceFeed(state: WindowState, message: FeedMessage): WindowState {
  switch (message.kind) {
    case 'state':
      return {
        plugin: message.plugin,
        preferences: message.preferences,
        connected: message.connected,
        grant: message.grant ?? null,
        icon: state.icon,
      };
    case 'grant':
      return { ...state, grant: message.grant };
    case 'plugin':
      return { ...state, plugin: message.plugin };
    case 'preferences':
      return { ...state, preferences: message.preferences };
    case 'icon':
      return { ...state, icon: message.icon.dataUrl };
    case 'connection':
      return { ...state, connected: message.connected };
    default:
      return state;
  }
}
