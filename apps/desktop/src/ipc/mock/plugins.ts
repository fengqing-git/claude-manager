import { MAX_PLUGIN_FOLDERS } from '@/features/plugins/folders/pluginFolders';
import { resolveLanguage } from '@/i18n';
import { DaemonError } from '../errors';
import type {
  ErrorCode,
  InstalledPlugin,
  InstalledPlugins,
  Language,
  PluginAbilities,
  PluginLogLine,
  PluginPhase,
  RemovedPlugin,
} from '../types';
import { HOME, ids } from './fixtures';
import { pluginIdOf } from './pluginIds';
import type { MockRuntime } from './runtime';
import { sampleIcon } from './store/icons';
import { abilitiesOf, sampleBySlug } from './store/model';

/**
 * Which plugins the browser preview starts with: `?plugins=all` adds one in every state the
 * design doesn't show (turned off, stopped by Claude Manager, failing, an update that failed,
 * just removed), and `empty` has none.
 */
export type PluginsMode = 'design' | 'all' | 'empty';

export function pluginsModeFromUrl(): PluginsMode {
  if (typeof window === 'undefined') return 'design';
  const mode = new URLSearchParams(window.location.search).get('plugins');
  return mode === 'all' || mode === 'empty' ? mode : 'design';
}

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const KEEP = 7 * DAY;
const TEAM = 'Claude Manager 團隊';
const NO_ABILITIES = { sees: [], does: [], connects: [] };

/** What the store says a sample plugin does, so a page drawn from this computer says the same. */
function abilitiesFor(slug: string): PluginAbilities {
  const sample = sampleBySlug(slug);
  return sample ? abilitiesOf(sample, 'zh-TW') : NO_ABILITIES;
}

type Fields = Partial<InstalledPlugin> & Pick<InstalledPlugin, 'slug' | 'name'>;

function plugin(now: number, fields: Fields, daysSinceUpdate: number): InstalledPlugin {
  return {
    id: pluginIdOf(fields.slug),
    version: '1.0.0',
    build: 1,
    kind: 'app',
    native: false,
    tier: 'official',
    publisher: TEAM,
    enabled: true,
    state: 'running',
    blocked: null,
    accounts: [],
    folders: [],
    abilities: abilitiesFor(fields.slug),
    placements: [{ id: 'main', place: 'sidebar', entry: 'ui/index.html', title: fields.name }],
    update: null,
    maintenance: false,
    installedAt: new Date(now - (daysSinceUpdate + 30) * DAY).toISOString(),
    updatedAt: new Date(now - daysSinceUpdate * DAY).toISOString(),
    ...fields,
  };
}

/** The five plugins 「已安裝」 usually shows. */
function usualPlugins(now: number): InstalledPlugin[] {
  return [
    plugin(now, { slug: 'proxy-health', name: '代理健康檢查', version: '1.1.0' }, 9),
    plugin(
      now,
      {
        slug: 'chat-export',
        name: '對話匯出',
        tier: 'regular',
        publisher: '阿哲',
        version: '2.2.4',
        update: { version: '2.3.0', build: 1 },
      },
      16,
    ),
    plugin(
      now,
      {
        slug: 'quota-radar',
        name: '額度雷達',
        kind: 'account',
        version: '1.4.2',
        accounts: [ids.work, ids.research],
        update: { version: '1.5.0', build: 2 },
      },
      10,
    ),
    plugin(
      now,
      {
        slug: 'prompt-snippets',
        name: '提示詞片語庫',
        kind: 'account',
        tier: 'regular',
        publisher: '小島工坊',
        version: '3.0.2',
        accounts: [ids.work],
        // It opens conversations, which read these two folders shared with Work.
        folders: [`${HOME}/Developer/app`, `${HOME}/Developer/website`],
      },
      4,
    ),
    plugin(
      now,
      {
        slug: 'translate-polish',
        name: '翻譯潤稿',
        kind: 'account',
        tier: 'regular',
        publisher: '林語',
        version: '1.8.1',
        accounts: [ids.personal],
        maintenance: true,
      },
      21,
    ),
  ];
}

/** One more in each state the usual five don't show. */
function otherPlugins(now: number): InstalledPlugin[] {
  return [
    plugin(
      now,
      {
        slug: 'link-preview',
        name: '連結預覽',
        tier: 'regular',
        publisher: '靜原設計',
        version: '1.2.6',
        update: { version: '1.3.2', build: 3 },
        failedUpdate: {
          version: '1.3.2',
          build: 3,
          at: new Date(now - 3 * HOUR).toISOString(),
          reason: 'crashed',
        },
      },
      12,
    ),
    plugin(
      now,
      {
        slug: 'weather-helper',
        name: '天氣小幫手',
        tier: 'partner',
        publisher: 'Sky Studio',
        version: '1.2.0',
        enabled: false,
        state: 'stopped',
      },
      2,
    ),
    plugin(
      now,
      {
        slug: 'clipboard-sync',
        name: '剪貼簿同步',
        tier: 'regular',
        publisher: 'Moss',
        version: '0.9.3',
        state: 'stopped',
        blocked: { action: 'disable', reason: '這個版本會把剪貼簿內容傳到說明以外的網域。' },
      },
      30,
    ),
    plugin(
      now,
      {
        slug: 'focus-timer',
        name: '專注計時',
        kind: 'account',
        tier: 'regular',
        publisher: null,
        version: '2.0.1',
        accounts: [ids.work, ids.personal, ids.clientA],
        state: 'failed',
        placements: [],
        update: { version: '2.1.0', build: 4 },
      },
      6,
    ),
  ];
}

function removedPlugins(now: number): RemovedPlugin[] {
  const removedAt = now - 2 * DAY;
  return [
    {
      id: pluginIdOf('pomodoro'),
      slug: 'pomodoro',
      name: '番茄鐘',
      version: '1.3.0',
      removedAt: new Date(removedAt).toISOString(),
      restorableUntil: new Date(removedAt + KEEP).toISOString(),
    },
  ];
}

/** The samples' names in every language, as their manifests' `names` give them. */
const NAMES: Readonly<Record<string, Readonly<Record<Language, string>>>> = {
  'proxy-health': {
    'zh-TW': '代理健康檢查',
    'zh-CN': '代理健康检查',
    en: 'Proxy Health',
    ja: 'プロキシ診断',
  },
  'chat-export': {
    'zh-TW': '對話匯出',
    'zh-CN': '对话导出',
    en: 'Chat Export',
    ja: '会話エクスポート',
  },
  'quota-radar': {
    'zh-TW': '額度雷達',
    'zh-CN': '额度雷达',
    en: 'Quota Radar',
    ja: '使用量レーダー',
  },
  'prompt-snippets': {
    'zh-TW': '提示詞片語庫',
    'zh-CN': '提示词片语库',
    en: 'Prompt Snippets',
    ja: 'プロンプト集',
  },
  'translate-polish': {
    'zh-TW': '翻譯潤稿',
    'zh-CN': '翻译润稿',
    en: 'Translate & Polish',
    ja: '翻訳と推敲',
  },
  'link-preview': {
    'zh-TW': '連結預覽',
    'zh-CN': '链接预览',
    en: 'Link Preview',
    ja: 'リンクプレビュー',
  },
  'weather-helper': {
    'zh-TW': '天氣小幫手',
    'zh-CN': '天气小帮手',
    en: 'Weather Helper',
    ja: 'お天気ヘルパー',
  },
  'clipboard-sync': {
    'zh-TW': '剪貼簿同步',
    'zh-CN': '剪贴板同步',
    en: 'Clipboard Sync',
    ja: 'クリップボード同期',
  },
  'focus-timer': {
    'zh-TW': '專注計時',
    'zh-CN': '专注计时',
    en: 'Focus Timer',
    ja: '集中タイマー',
  },
  pomodoro: { 'zh-TW': '番茄鐘', 'zh-CN': '番茄钟', en: 'Pomodoro', ja: 'ポモドーロ' },
};

/** A plugin's name in `language`, as the daemon picks it; `name` for one without names. */
function nameIn(slug: string, name: string, language: Language): string {
  return NAMES[slug]?.[language] ?? name;
}

/** `item` as the daemon shows it in `language`: named, and its pages titled, in it. */
function shownIn(item: InstalledPlugin, language: Language): InstalledPlugin {
  const name = nameIn(item.slug, item.name, language);
  return {
    ...structuredClone(item),
    name,
    placements: item.placements.map((page) =>
      page.title === item.name ? { ...page, title: name } : { ...page },
    ),
  };
}

function fail(code: ErrorCode, message: string, params?: Record<string, string>): never {
  throw new DaemonError({ code, message, ...(params ? { params } : {}) });
}

const PHASES: readonly PluginPhase[] = [
  'downloading',
  'verifying',
  'unpacking',
  'preparing',
  'starting',
];

/** The plugins installed on this computer, as the daemon keeps them. */
export class MockPlugins {
  private plugins: InstalledPlugin[];
  private removed: RemovedPlugin[];
  /** What was uninstalled, kept whole so restoring brings back the same plugin. */
  private readonly kept = new Map<string, InstalledPlugin>();
  private autoUpdate = true;
  /** When the store last answered about every plugin. */
  private checkedAt: string | undefined;
  /** Installs and updates under way, by slug; `plugin.cancel` stops one. */
  private readonly running = new Map<string, () => void>();
  /** The language the list was last shown in. */
  private shown: Language;

  constructor(
    private readonly runtime: MockRuntime,
    mode: PluginsMode = pluginsModeFromUrl(),
  ) {
    const now = runtime.now();
    this.plugins = mode === 'empty' ? [] : usualPlugins(now);
    this.removed = mode === 'all' ? removedPlugins(now) : [];
    if (mode === 'all') this.plugins.push(...otherPlugins(now));
    if (mode !== 'empty') this.checkedAt = new Date(now - 2 * HOUR).toISOString();
    this.shown = this.language();
    // The names follow the app's language, as the daemon tells the windows again.
    runtime.subscribe((event) => {
      if (event.event !== 'prefs.changed') return;
      const language = this.language();
      if (language === this.shown) return;
      this.shown = language;
      this.changed();
    });
  }

  /** The app's language, as the daemon resolves it from the preference. */
  private language(): Language {
    const system = typeof navigator === 'undefined' ? [] : navigator.languages;
    return resolveLanguage(this.runtime.state.preferences.language, system);
  }

  /** The installed plugin with this slug, if any. */
  findBySlug(slug: string): InstalledPlugin | undefined {
    return this.plugins.find((item) => item.slug === slug);
  }

  /** Whether the plugin was ever installed here, so its member may rate it. */
  wasInstalled(slug: string): boolean {
    return (
      this.findBySlug(slug) !== undefined ||
      this.removed.some((item) => item.slug === slug) ||
      [...this.kept.values()].some((item) => item.slug === slug)
    );
  }

  isBusy(slug: string): boolean {
    return this.running.has(slug);
  }

  /**
   * Lets `plugin.cancel` stop work under way for `slug`; the returned call forgets it and says it
   * is over.
   */
  track(slug: string, stop: () => void): () => void {
    this.running.set(slug, stop);
    return () => {
      if (this.running.get(slug) === stop) this.running.delete(slug);
      this.changed();
    };
  }

  /**
   * `folders` as the background service takes them: at most `MAX_PLUGIN_FOLDERS`, each a folder
   * shared with an account, once each.
   */
  sharedFolders(folders: unknown): string[] {
    if (!Array.isArray(folders) || folders.length > MAX_PLUGIN_FOLDERS) {
      fail('invalid_request', `at most ${MAX_PLUGIN_FOLDERS} folders`, { field: 'folders' });
    }
    const picked: string[] = [];
    for (const path of folders) {
      const isShared = this.runtime.state.folders.some(
        (folder) => folder.path === path && folder.instances.length > 0,
      );
      if (typeof path !== 'string' || !isShared) {
        fail('folder_not_shared', 'the folder is not shared with any account', {
          path: String(path),
        });
      }
      if (!picked.includes(path)) picked.push(path);
    }
    return picked;
  }

  /** Adds a newly installed plugin, as `plugin.install` would. */
  add(installed: InstalledPlugin): void {
    this.plugins = [...this.plugins.filter((other) => other.id !== installed.id), installed];
    this.removed = this.removed.filter((other) => other.id !== installed.id);
    this.changed();
  }

  /** The installed plugin with this id, if any. */
  get(id: string): InstalledPlugin | undefined {
    return this.plugins.find((item) => item.id === id);
  }

  /** Changes an installed plugin, as a new build of it or a switch in developer mode does. */
  patch(id: string, change: Partial<InstalledPlugin>): void {
    const item = this.get(id);
    if (!item) return;
    Object.assign(item, structuredClone(change));
    this.changed();
  }

  /** Takes a plugin away for good, keeping nothing to restore. */
  remove(id: string): void {
    this.plugins = this.plugins.filter((other) => other.id !== id);
    this.changed();
  }

  private snapshot(): InstalledPlugins {
    const language = this.language();
    return {
      plugins: this.plugins.map((item) => ({
        ...shownIn(item, language),
        ...(this.isBusy(item.slug) ? { updating: true } : {}),
      })),
      removed: this.removed.map((item) => ({
        ...item,
        name: nameIn(item.slug, item.name, language),
      })),
      autoUpdate: this.autoUpdate,
      ...(this.checkedAt ? { checkedAt: this.checkedAt } : {}),
    };
  }

  private changed(): void {
    this.runtime.emit({ event: 'plugin.changed', data: this.snapshot() });
  }

  private find(id: unknown): InstalledPlugin {
    const found = this.plugins.find((item) => item.id === id);
    return found ?? fail('not_found', 'not installed', { what: 'plugin' });
  }

  /** `plugin.setEnabled`. */
  setEnabled(id: unknown, enabled: boolean): null {
    const item = this.find(id);
    if (enabled && item.blocked) fail('plugin_blocked', 'stopped by Claude Manager');
    item.enabled = enabled;
    item.state = enabled ? 'running' : 'stopped';
    this.changed();
    return null;
  }

  private async update(id: unknown): Promise<null> {
    const item = this.find(id);
    const target = item.update;
    if (!target) return null;
    let cancelled = false;
    const untrack = this.track(item.slug, () => {
      cancelled = true;
    });
    this.changed();
    try {
      const total = 2_400_000;
      for (const [index, phase] of PHASES.entries()) {
        const steps = phase === 'downloading' ? 4 : 1;
        for (let step = 1; step <= steps; step += 1) {
          if (cancelled) fail('cancelled', 'update cancelled');
          const received = phase === 'downloading' ? (total * step) / steps : total;
          this.runtime.emit({
            event: 'plugin.progress',
            data: { slug: item.slug, phase, receivedBytes: received, totalBytes: total },
          });
          if (this.runtime.options.live) await this.runtime.sleep(index === 0 ? 450 : 350);
        }
      }
      if (cancelled) fail('cancelled', 'update cancelled');
      if (item.slug === 'focus-timer') {
        item.failedUpdate = { ...target, at: this.runtime.timestamp(), reason: 'start' };
        this.changed();
        fail('plugin_package_invalid', 'the new version did not start', { reason: 'start' });
      }
      item.version = target.version;
      item.build = target.build;
      item.update = null;
      delete item.failedUpdate;
      item.state = item.enabled ? 'running' : 'stopped';
      item.updatedAt = this.runtime.timestamp();
      this.changed();
      return null;
    } finally {
      untrack();
    }
  }

  /** Installs what a check found one after the other, as the background service does by itself. */
  private async updateAll(): Promise<void> {
    for (const { id, update, failedUpdate } of [...this.plugins]) {
      if (update && !failedUpdate) await this.update(id).catch(() => undefined);
    }
  }

  private uninstall(id: unknown): null {
    const item = this.find(id);
    const now = this.runtime.now();
    this.plugins = this.plugins.filter((other) => other !== item);
    this.removed = [
      {
        id: item.id,
        slug: item.slug,
        name: item.name,
        version: item.version,
        removedAt: new Date(now).toISOString(),
        restorableUntil: new Date(now + KEEP).toISOString(),
      },
      ...this.removed.filter((other) => other.id !== item.id),
    ];
    this.kept.set(item.id, item);
    this.changed();
    return null;
  }

  private restore(id: unknown): null {
    const removed = this.removed.find((other) => other.id === id);
    if (!removed) fail('not_found', 'nothing kept to restore', { what: 'plugin' });
    const item =
      this.kept.get(removed.id) ??
      plugin(
        this.runtime.now(),
        { slug: removed.slug, name: removed.name, version: removed.version, id: removed.id },
        0,
      );
    this.removed = this.removed.filter((other) => other !== removed);
    this.plugins = [...this.plugins, item];
    this.changed();
    return null;
  }

  private logs(id: unknown): PluginLogLine[] {
    const item = this.find(id);
    const now = this.runtime.now();
    const line = (minutes: number, level: PluginLogLine['level'], message: string) => ({
      at: new Date(now - minutes * 60_000).toISOString(),
      level,
      message,
    });
    if (item.state === 'failed') {
      return [
        line(14, 'info', `started ${item.slug} ${item.version}`),
        line(
          14,
          'error',
          'panicked at src/lib.rs:42:9: index out of bounds: the len is 3 but the index is 3',
        ),
        line(9, 'info', `started ${item.slug} ${item.version}`),
        line(9, 'error', 'exited 3 times within 10 seconds; not restarting'),
      ];
    }
    return [
      line(180, 'info', `started ${item.slug} ${item.version}`),
      line(120, 'debug', 'subscribed to accounts.changed'),
      line(95, 'info', 'read 4 accounts'),
      line(35, 'warn', 'usage for Research is below 15%'),
      line(3, 'info', 'refreshed in 212 ms'),
    ];
  }

  handlers(): Record<string, (params: unknown) => unknown> {
    const field = (params: unknown, name: string) => (params as Record<string, unknown>)[name];
    return {
      'plugin.list': () => this.snapshot(),
      'plugin.setEnabled': (params) =>
        this.setEnabled(field(params, 'plugin'), field(params, 'enabled') === true),
      'plugin.setAutoUpdate': (params) => {
        this.autoUpdate = field(params, 'enabled') === true;
        this.changed();
        return null;
      },
      'plugin.update': (params) => this.update(field(params, 'plugin')),
      'plugin.cancel': (params) => {
        this.running.get(String(field(params, 'slug')))?.();
        return null;
      },
      'plugin.checkUpdates': async () => {
        if (this.runtime.options.live) await this.runtime.sleep(900);
        if (this.plugins.length > 0) {
          this.checkedAt = this.runtime.timestamp();
          this.changed();
        }
        if (this.runtime.options.live && this.autoUpdate) void this.updateAll();
        return this.snapshot();
      },
      'plugin.setAccounts': (params) => {
        const item = this.find(field(params, 'plugin'));
        const accounts = field(params, 'accounts');
        if (item.kind !== 'account' || !Array.isArray(accounts) || accounts.length === 0) {
          fail('invalid_request', 'accounts', { field: 'accounts' });
        }
        item.accounts = accounts.filter(
          (account): account is string => typeof account === 'string',
        );
        this.changed();
        return null;
      },
      'plugin.setFolders': (params) => {
        const item = this.find(field(params, 'plugin'));
        item.folders = this.sharedFolders(field(params, 'folders'));
        this.changed();
        return null;
      },
      'plugin.uninstall': (params) => this.uninstall(field(params, 'plugin')),
      'plugin.restore': (params) => this.restore(field(params, 'plugin')),
      'plugin.logs': (params) => this.logs(field(params, 'plugin')),
      'plugin.icon': (params) => {
        const id = field(params, 'plugin');
        const item = this.plugins.find((other) => other.id === id);
        const dataUrl = item ? sampleIcon(item.slug) : null;
        return dataUrl ? { dataUrl } : fail('not_found', 'no icon', { what: 'image' });
      },
    };
  }
}
