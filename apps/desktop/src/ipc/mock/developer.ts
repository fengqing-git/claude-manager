import type { Methods } from '../methods';
import type {
  DevAccess,
  DevBuild,
  DevBuildResult,
  DevPlugin,
  DevPreview,
  DevStatus,
  DevTurnedOff,
  InstalledPlugin,
} from '../types';
import { MockPluginActivity } from './developerActivity';
import { type DevRun, DevSteps } from './developerBuilds';
import {
  addedAbilities,
  BUILDING_LINES,
  cargoLines,
  compilerFailure,
  compilingBuild,
  type DevFailure,
  type DevLoaded,
  type DevManifest,
  devQuotaRadar,
  endFailed,
  FETCH_LINES,
  isNothing,
  loadedOf,
  manifestOf,
  newBuild,
  notAPluginFailure,
  outcomeOf,
  previewOf,
  quotaRadarBuild,
  toolchainFailure,
  weatherCard,
  weatherCardBuildFailed,
  wordCountBuildFailed,
} from './developerSamples';
import { pluginIdOf } from './pluginIds';
import type { MockPlugins } from './plugins';
import { MockPresence } from './remotePresence';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

/** `plugin.devTool` is for `cm plugins mcp`, which Claude Code runs; the app never calls it. */
type DevMethod = Exclude<
  keyof Methods & (`plugin.dev${string}` | 'plugin.setEnabled'),
  'plugin.devTool'
>;

const SCENARIOS = [
  'off',
  'on',
  'building',
  'failed',
  'running',
  'disabled',
  'turnedOff',
  'suspended',
] as const;

/**
 * Where the browser preview starts developer mode: `?dev=off` (a developer who has not turned it
 * on), `on`, `building`, `failed`, `running`, `disabled` (its plugin turned off), `turnedOff`
 * (it went off by itself) or `suspended` (a developer the store suspended). Without it, the
 * person signed in is not a developer.
 */
export type DevScenario = 'none' | (typeof SCENARIOS)[number];

export function devModeFromUrl(): DevScenario {
  if (typeof window === 'undefined') return 'none';
  const value = new URLSearchParams(window.location.search).get('dev');
  return SCENARIOS.find((scenario) => scenario === value) ?? 'none';
}

/** How often the `building` preview's compiler writes a line. */
const LINE_EVERY = 700;
/** The store's 額度雷達 writes so much that its log keeps only the newest lines. */
const CHATTY = pluginIdOf('quota-radar');

/** A build that may be installed: a first load, a folder taking another's place, or one waiting. */
interface DevPackage {
  build: DevBuild;
  manifest: DevManifest;
  preview: DevPreview;
}

function later(first: string, second: string): string {
  return Date.parse(first) >= Date.parse(second) ? first : second;
}

/** Developer mode on this computer, with the plugins it loaded from folders among the others. */
export class MockDeveloper {
  private readonly presence: MockPresence;
  private readonly steps: DevSteps;
  private readonly activity: MockPluginActivity;
  /** Who the person is to the store, as the daemon last asked it. */
  private access: DevAccess;
  private enabled: boolean;
  private turnedOff: DevTurnedOff | null = null;
  /** The build under way, or else the last one. */
  private latest: DevBuild | null = null;
  private loaded: DevPlugin[] = [];
  /** The build under way, which `plugin.devCancel` stops. */
  private run: DevRun | null = null;
  private nextBuild = 1;
  private readonly packages = new Map<string, DevPackage>();
  /** The last build number cm-plugin gave each plugin installed here, by id. */
  private readonly numbers = new Map<string, number>();
  /** When plugins first loaded after the daemon started, by id. */
  private readonly firstLoaded = new Map<string, string>();
  /** Folders whose manifest moved on from the sample's version. */
  private readonly versions = new Map<string, string>();

  constructor(
    private readonly runtime: MockRuntime,
    private readonly plugins: MockPlugins,
    scenario: DevScenario = devModeFromUrl(),
    private readonly isSignedIn: () => boolean = () => true,
  ) {
    this.presence = new MockPresence(runtime);
    this.steps = new DevSteps(runtime, () => this.changed());
    this.activity = new MockPluginActivity(runtime);
    this.access =
      scenario === 'none' ? 'notDeveloper' : scenario === 'suspended' ? 'suspended' : 'developer';
    this.enabled = !['none', 'off', 'turnedOff', 'suspended'].includes(scenario);
    this.begin(scenario);
  }

  handlers() {
    return {
      'plugin.devStatus': () => this.status(),
      'plugin.devSetEnabled': this.setEnabled,
      'plugin.devBuild': this.devBuild,
      'plugin.devCancel': this.devCancel,
      'plugin.devInstall': this.devInstall,
      'plugin.devReload': this.devReload,
      'plugin.devSetAutoReload': this.devSetAutoReload,
      'plugin.devRemove': this.devRemove,
      'plugin.devLogs': this.devLogs,
      'plugin.devUsage': this.devUsage,
      // Plugins loaded from folders start only in developer mode.
      'plugin.setEnabled': this.setPluginEnabled,
    } satisfies { [M in DevMethod]: Handler<M> };
  }

  // ── The previews ──

  private begin(scenario: DevScenario): void {
    const now = this.runtime.now();
    switch (scenario) {
      case 'building':
        this.latest = compilingBuild(now);
        this.run = this.keepCompiling(this.latest);
        break;
      case 'failed': {
        const weather = weatherCard(now);
        weather.dev.lastBuild = weatherCardBuildFailed(now, weather.dev.id);
        this.versions.set(weather.dev.folder, '0.3.1');
        this.load(weather);
        this.latest = wordCountBuildFailed(now);
        break;
      }
      case 'running': {
        const radar = devQuotaRadar(now);
        this.load(radar);
        this.latest = quotaRadarBuild(radar.dev);
        break;
      }
      case 'disabled': {
        const weather = weatherCard(now);
        weather.dev.autoReload = false;
        weather.installed.enabled = false;
        weather.installed.state = 'stopped';
        this.load(weather);
        break;
      }
      case 'turnedOff': {
        const weather = weatherCard(now);
        weather.installed.state = 'stopped';
        this.turnedOff = 'otherPerson';
        this.load(weather);
        break;
      }
    }
    const builds = [this.latest, ...this.loaded.map((plugin) => plugin.lastBuild)];
    this.nextBuild = Math.max(0, ...builds.map((build) => build?.id ?? 0)) + 1;
  }

  /** `?dev=building`: a first load compiling as the app opens, which never ends by itself. */
  private keepCompiling(build: DevBuild): DevRun {
    const run: DevRun = { build, cancelled: false, stop: () => {} };
    if (!this.runtime.options.live) return run;
    let index = 0;
    const next = () => {
      index += 1;
      build.line = BUILDING_LINES[index % BUILDING_LINES.length] ?? null;
      this.changed();
      run.stop = this.runtime.schedule(LINE_EVERY, next);
    };
    run.stop = this.runtime.schedule(LINE_EVERY, next);
    return run;
  }

  private load({ dev, installed }: DevLoaded): void {
    this.loaded.push(dev);
    this.plugins.add(installed);
  }

  // ── State ──

  /** Who the person is to the store, whoever is signed in now. */
  get storeAccess(): DevAccess {
    return this.access;
  }

  /** The daemon asked the store again, as it does once an application was approved. */
  setAccess(access: DevAccess): void {
    if (access === this.access) return;
    this.access = access;
    this.changed();
  }

  private status(): DevStatus {
    const access = this.isSignedIn() ? this.access : 'signedOut';
    const status: DevStatus = {
      access,
      tier: access === 'developer' ? 'regular' : null,
      enabled: this.enabled,
      turnedOff: this.turnedOff,
      build: this.latest,
      plugins: this.loaded,
    };
    return structuredClone(status);
  }

  private changed(): void {
    this.runtime.emit({ event: 'plugin.devChanged', data: this.status() });
  }

  private needsOn(): void {
    if (!this.enabled) this.runtime.fail('developer_mode_off', 'developer mode is off');
  }

  private devPlugin(id: string): DevPlugin {
    const found = this.loaded.find((plugin) => plugin.id === id);
    return found ?? this.runtime.fail('not_found', 'not from a folder', { what: 'plugin' });
  }

  private installed(id: string): InstalledPlugin {
    const found = this.plugins.get(id);
    return found ?? this.runtime.fail('not_found', 'not installed', { what: 'plugin' });
  }

  private manifest(folder: string): DevManifest {
    const manifest = manifestOf(folder);
    const version = this.versions.get(folder);
    return version ? { ...manifest, version } : manifest;
  }

  // ── Turning it on and off ──

  private setEnabled: Handler<'plugin.devSetEnabled'> = async ({ enabled }) => {
    if (enabled === this.enabled) {
      // Turning it off again dismisses why it went off by itself.
      if (!enabled && this.turnedOff) {
        this.turnedOff = null;
        this.changed();
      }
      return this.status();
    }
    if (enabled) await this.verify();
    this.enabled = enabled;
    if (enabled) this.turnedOff = null;
    else this.forgetBuilds();
    for (const plugin of this.loaded) {
      const runs = enabled && this.plugins.get(plugin.id)?.enabled === true;
      this.plugins.patch(plugin.id, { state: runs ? 'running' : 'stopped' });
    }
    this.changed();
    return this.status();
  };

  /** As the daemon asks: a developer at the store, whom the system verified just now. */
  private async verify(): Promise<void> {
    const access = this.isSignedIn() ? this.access : 'signedOut';
    if (access !== 'developer') {
      this.runtime.fail('not_developer', 'developer mode is for developers at the store', {
        reason: access,
      });
    }
    // Nothing to verify with: the app's own confirmation is not enough here.
    if (this.presence.answer === 'unavailable') {
      this.runtime.fail('presence_unavailable', 'nothing on this computer can verify the person');
    }
    await this.presence.confirm();
  }

  private setPluginEnabled: Handler<'plugin.setEnabled'> = ({ plugin, enabled }) => {
    const isLoaded = this.loaded.some((other) => other.id === plugin);
    if (isLoaded && enabled && !this.enabled) {
      this.runtime.fail('developer_mode_off', 'plugins from folders run only in developer mode');
    }
    return this.plugins.setEnabled(plugin, enabled);
  };

  // ── Building ──

  private devBuild: Handler<'plugin.devBuild'> = ({ folder }) => {
    this.needsOn();
    const path = folder.length > 1 ? folder.replace(/[\\/]+$/, '') : folder;
    // A folder loaded already is built again as its plugin's next version.
    const plugin = this.loaded.find((other) => other.folder === path) ?? null;
    return this.build(path, plugin);
  };

  private devReload: Handler<'plugin.devReload'> = ({ plugin }) => {
    this.needsOn();
    const target = this.devPlugin(plugin);
    return this.build(target.folder, target);
  };

  /** As in the daemon, this one, `devSetAutoReload` and `devRemove` work with the mode off too. */
  private devCancel: Handler<'plugin.devCancel'> = () => {
    if (this.cancelRun()) this.changed();
    return null;
  };

  /** One run of cm-plugin on `folder`; with `target`, a new version of a plugin loaded from it. */
  private async build(folder: string, target: DevPlugin | null): Promise<DevBuildResult> {
    if (this.run) this.runtime.fail('busy', 'another build is under way', { reason: 'build' });
    const build = newBuild(this.nextBuild, folder, target?.id ?? null, this.runtime.timestamp());
    const run: DevRun = { build, cancelled: false, stop: () => {} };
    this.nextBuild += 1;
    this.run = run;
    this.latest = build;
    if (target) target.lastBuild = build;
    try {
      return structuredClone(await this.buildSteps(run));
    } finally {
      if (this.run === run) this.run = null;
    }
  }

  private async buildSteps(run: DevRun): Promise<DevBuildResult> {
    const { build } = run;
    const outcome = outcomeOf(build.folder);
    if (outcome === 'notAPlugin') {
      await this.steps.run(run, 'check', { fails: true });
      return this.failed(run, notAPluginFailure(build.folder));
    }
    await this.steps.run(run, 'check');
    const manifest = this.manifest(build.folder);
    build.slug = manifest.slug;
    build.version = manifest.version;
    if (outcome === 'toolchain') {
      await this.steps.run(run, 'fetch', { fails: true });
      return this.failed(run, toolchainFailure(build.folder));
    }
    await this.steps.run(run, 'fetch', { lines: FETCH_LINES });
    const lines = cargoLines(build.folder, manifest);
    if (outcome === 'compiler') {
      await this.steps.run(run, 'build', { lines: lines.slice(0, 2), fails: true });
      return this.failed(run, compilerFailure(build.folder, manifest));
    }
    await this.steps.run(run, 'build', { lines });
    await this.steps.run(run, 'pack');
    return this.packed(run, manifest);
  }

  private failed(run: DevRun, failure: DevFailure): DevBuildResult {
    endFailed(run.build, failure, this.runtime.timestamp());
    this.changed();
    return { build: run.build, preview: null };
  }

  private succeeded(build: DevBuild): void {
    build.state = 'succeeded';
    build.finishedAt = this.runtime.timestamp();
    build.line = null;
    this.changed();
  }

  /**
   * What a packed build comes to, as the daemon decides it: a new version of the plugin loaded
   * from this folder runs at once unless it may do more, and then waits for the person; a first
   * load, or a folder taking the place of another with the same slug, shows its install panel.
   */
  private async packed(run: DevRun, manifest: DevManifest): Promise<DevBuildResult> {
    const { build } = run;
    const loaded = this.loaded.find((plugin) => plugin.slug === manifest.slug) ?? null;
    const before = loaded ? this.installed(loaded.id).abilities : null;
    const added = before ? addedAbilities(manifest.abilities, before) : manifest.abilities;
    const number = loaded ? this.nextNumber(loaded) : 1;
    const isSameFolder = loaded?.folder === build.folder;
    const replaces = loaded && !isSameFolder ? loaded.folder : null;
    const preview = previewOf(manifest, build, number, added, replaces);
    if (loaded && isSameFolder && isNothing(added)) {
      await this.steps.run(run, 'install');
      this.switchTo(loaded, preview);
      this.succeeded(build);
      return { build, preview: null };
    }
    this.dropPackagesOf(preview.plugin.id);
    this.packages.set(preview.plugin.package, { build, manifest, preview });
    if (loaded) {
      loaded.lastBuild = null;
      if (isSameFolder) loaded.waiting = preview;
    }
    this.succeeded(build);
    return { build, preview };
  }

  /** cm-plugin numbers the packages of a plugin installed here one after another. */
  private nextNumber(plugin: DevPlugin): number {
    const next = Math.max(this.numbers.get(plugin.id) ?? 0, plugin.build) + 1;
    this.numbers.set(plugin.id, next);
    return next;
  }

  /** Stops the build under way: it ends `cancelled`, and whoever waits for it hears so. */
  private cancelRun(): boolean {
    const { run } = this;
    if (!run) return false;
    this.run = null;
    run.cancelled = true;
    run.stop();
    run.build.state = 'cancelled';
    run.build.finishedAt = this.runtime.timestamp();
    run.build.line = null;
    return true;
  }

  // ── Installing ──

  private devInstall: Handler<'plugin.devInstall'> = async ({ package: name, accounts }) => {
    this.needsOn();
    const ready = this.packages.get(name);
    if (!ready) return this.runtime.fail('not_found', 'no such build', { what: 'package' });
    const { id, kind } = ready.preview.plugin;
    const target = this.loaded.find((plugin) => plugin.id === id) ?? null;
    // The installer's rule for a plugin new here: accounts for one at account level, none for an
    // app. A plugin installed already keeps its accounts.
    const hasAccounts = accounts.length > 0;
    if (!target && hasAccounts !== (kind === 'account')) {
      this.runtime.fail('invalid_request', 'accounts', { field: 'accounts' });
    }
    if (this.run) this.runtime.fail('busy', 'another build is under way', { reason: 'build' });
    const { build } = ready;
    const run: DevRun = { build, cancelled: false, stop: () => {} };
    this.packages.delete(name);
    if (target) target.waiting = null;
    build.plugin = id;
    build.state = 'running';
    build.finishedAt = null;
    this.run = run;
    this.latest = build;
    try {
      await this.steps.run(run, 'install');
    } finally {
      if (this.run === run) this.run = null;
    }
    if (target) this.switchTo(target, ready.preview);
    else this.firstLoad(ready, accounts);
    this.succeeded(build);
    return null;
  };

  private firstLoad({ manifest, preview }: DevPackage, accounts: string[]): void {
    const now = this.runtime.timestamp();
    const loaded = loadedOf(manifest, preview.folder, preview.plugin.build, now, accounts);
    this.loaded.push(loaded.dev);
    this.firstLoaded.set(loaded.dev.id, now);
    this.plugins.add(loaded.installed);
  }

  /** A new build becomes the version that runs, from the folder it was built in. */
  private switchTo(target: DevPlugin, preview: DevPreview): void {
    const { version, build, abilities } = preview.plugin;
    const now = this.runtime.timestamp();
    target.folder = preview.folder;
    target.version = version;
    target.build = build;
    target.loadedAt = now;
    target.lastBuild = null;
    this.dropPackagesOf(target.id);
    const dev = { slug: target.slug, folder: target.folder };
    this.plugins.patch(target.id, { version, build, abilities, updatedAt: now, dev });
    this.activity.write(target.id, 'info', `reloaded ${target.slug} ${version} (build ${build})`);
  }

  /** A new build of a plugin takes the place of any of its builds not installed yet. */
  private dropPackagesOf(plugin: string): void {
    for (const [name, ready] of this.packages) {
      if (ready.preview.plugin.id === plugin) this.packages.delete(name);
    }
    const loaded = this.loaded.find((other) => other.id === plugin);
    if (loaded) loaded.waiting = null;
  }

  /** Going off stops the build under way and drops the builds not installed yet. */
  private forgetBuilds(): void {
    this.cancelRun();
    this.packages.clear();
    for (const plugin of this.loaded) plugin.waiting = null;
  }

  // ── Plugins loaded from folders ──

  private devSetAutoReload: Handler<'plugin.devSetAutoReload'> = ({ plugin, enabled }) => {
    this.devPlugin(plugin).autoReload = enabled;
    this.changed();
    return null;
  };

  private devRemove: Handler<'plugin.devRemove'> = ({ plugin, deleteData }) => {
    const target = this.devPlugin(plugin);
    if (this.run?.build.plugin === target.id) this.cancelRun();
    this.dropPackagesOf(target.id);
    this.numbers.delete(target.id);
    this.loaded = this.loaded.filter((other) => other !== target);
    this.plugins.remove(target.id);
    // Kept, its log and usage are there again for the next folder loaded with its slug.
    if (deleteData) this.activity.forget(target.id);
    this.changed();
    return null;
  };

  // ── Any plugin ──

  private devLogs: Handler<'plugin.devLogs'> = ({ plugin, after }) => {
    this.needsOn();
    return this.activity.logsOf(this.installed(plugin), after, plugin === CHATTY);
  };

  private devUsage: Handler<'plugin.devUsage'> = ({ plugin }) => {
    this.needsOn();
    const installed = this.installed(plugin);
    const started = this.runtime.state.startedAt;
    const loadedAt = this.loaded.find((other) => other.id === plugin)?.loadedAt;
    // Counting begins at the daemon's start, or when a plugin first ran after it; the sample
    // plugins from folders ran before it.
    const firstRun = installed.dev ? started : later(started, installed.installedAt);
    const runningSince = loadedAt ?? later(started, installed.updatedAt);
    return this.activity.usageOf(installed, {
      since: this.firstLoaded.get(plugin) ?? firstRun,
      runningSince: installed.state === 'running' ? runningSince : null,
    });
  };
}
