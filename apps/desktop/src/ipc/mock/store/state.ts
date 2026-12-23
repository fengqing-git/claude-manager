import { apiError, DaemonError } from '../../errors';
import type { ErrorCode, InstalledPlugin, Language } from '../../types';
import { ids } from '../fixtures';
import type { MockPlugins } from '../plugins';
import type { MockRuntime } from '../runtime';
import type { CommunityMode } from '../storeCommunity';
import { abilitiesOf, idOf, numbersOf, type StoreNumbers, sampleBySlug, textIn } from './model';
import { PUBLISHERS, type Sample } from './samples';

/**
 * What the sample store does, from `?store=` in the address, several joined with commas:
 * `closed` hides it, `unanswered` never says whether it is open, `notInstallable` is a build
 * that can't install, `offline` can't reach the server, `slow` takes its time, `failMore` fails
 * the second page, `installFail` fails each install, `conflict` publishes a new build once
 * mid-install, `blocked` blocks every preview, `stopped` has Claude Manager stop one more
 * installed plugin, `none` starts with none installed, and `empty` has no plugins in the store
 * yet. The plugins installed here are the installed list's own, as `?plugins=` sets them.
 */
export type StoreFlag =
  | 'closed'
  | 'unanswered'
  | 'empty'
  | 'stopped'
  | 'none'
  | 'notInstallable'
  | 'offline'
  | 'slow'
  | 'failMore'
  | 'installFail'
  | 'conflict'
  | 'blocked';

export function storeFlagsFromUrl(): ReadonlySet<StoreFlag> {
  if (typeof window === 'undefined') return new Set();
  const value = new URLSearchParams(window.location.search).get('store') ?? '';
  return new Set(value.split(',').filter(Boolean) as StoreFlag[]);
}

/** The store's ratings and comments answer as its catalog does: offline or closed alike. */
export function communityModeOf(flags: ReadonlySet<StoreFlag>): CommunityMode | undefined {
  if (flags.has('offline')) return 'offline';
  if (flags.has('closed')) return 'closed';
  return undefined;
}

export function storeFailure(code: ErrorCode, params?: Record<string, string>): DaemonError {
  return new DaemonError(apiError(code, `sample store: ${code}`, params));
}

/** Where the store's counts come from: the ratings and comments members left. */
export interface StoreCommunityNumbers {
  summary(slug: string): StoreNumbers;
}

const STOP_REASON = '這個版本會把分頁裡的表單內容傳到開發者的伺服器，已停止執行。';

/**
 * The sample store's side of the background service. What is installed here, and what is under
 * way, are the installed list's: an install lands there and `plugin.cancel` stops it there.
 */
export class MockStoreState {
  /** The build the store hands out now, by slug, once `conflict` has replaced one. */
  readonly republished = new Set<string>();

  constructor(
    readonly runtime: MockRuntime,
    readonly plugins: MockPlugins,
    private readonly community: StoreCommunityNumbers | null,
    readonly flags: ReadonlySet<StoreFlag>,
    readonly isSignedIn: () => boolean,
  ) {
    const stopped = flags.has('stopped') ? sampleBySlug('tab-tidy') : undefined;
    if (stopped) {
      this.add(stopped, stopped.version, [ids.work], {
        state: 'stopped',
        blocked: { action: 'disable', reason: STOP_REASON },
      });
    }
  }

  /** Puts `sample` on this computer, which tells every window with `plugin.changed`. */
  add(
    sample: Sample,
    version: string,
    accounts: readonly string[],
    fields: Partial<InstalledPlugin> = {},
  ): void {
    const now = this.runtime.timestamp();
    const publisher = PUBLISHERS[sample.by];
    const name = textIn(sample.name, 'zh-TW');
    this.plugins.add({
      id: idOf(sample),
      slug: sample.slug,
      name,
      version,
      build: 40,
      kind: sample.kind,
      native: false,
      tier: publisher.tier,
      publisher: textIn(publisher.name, 'zh-TW'),
      enabled: true,
      state: 'running',
      blocked: null,
      accounts: sample.kind === 'account' ? [...accounts] : [],
      folders: [],
      abilities: abilitiesOf(sample, 'zh-TW'),
      placements: [{ id: 'main', place: 'sidebar', entry: 'ui/index.html', title: name }],
      update: null,
      maintenance: sample.maintenance ?? false,
      installedAt: now,
      updatedAt: now,
      ...fields,
    });
  }

  find(slug: string): InstalledPlugin | undefined {
    return this.plugins.findBySlug(slug);
  }

  /** The ratings and comments the store counts for `sample`, as members left them. */
  numbersOf(sample: Sample): StoreNumbers {
    return this.community?.summary(sample.slug) ?? numbersOf(sample);
  }

  /** The store's own answers take a moment, longer with `slow`. */
  async answer(milliseconds = 220): Promise<void> {
    if (this.flags.has('closed')) {
      await this.pause(milliseconds);
      throw storeFailure('store_closed');
    }
    if (this.flags.has('offline')) {
      await this.pause(milliseconds);
      throw storeFailure('server_unreachable');
    }
    await this.pause(this.flags.has('slow') ? milliseconds * 8 : milliseconds);
  }

  /** Waits as the real service would, except in a mock without latency, as tests use. */
  pause(milliseconds: number): Promise<void> {
    return this.runtime.sleep(this.runtime.options.latency > 0 ? milliseconds : 0);
  }

  languageOf(language: Language | undefined): Language {
    return language ?? 'zh-TW';
  }
}
