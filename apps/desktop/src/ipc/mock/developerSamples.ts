import type {
  DevBuild,
  DevPlugin,
  DevPreview,
  DevProblem,
  DevSeverity,
  DevStepTime,
  InstalledPlugin,
  PluginAbilities,
  PluginAbility,
  PluginKind,
} from '../types';
import { HOME, ids } from './fixtures';
import { pluginIdOf } from './pluginIds';
import { abilitiesOf, sampleBySlug } from './store/model';
import { connectSentence, DOES, SEES } from './store/sentences';

const SECOND = 1_000;
const MINUTE = 60 * SECOND;

/** What a plugin loaded from a folder runs as (`DEV_SLUG_PREFIX` in cm-proto). */
const DEV_PREFIX = 'dev--';
/** The developer signed in, whom the install panel names as the publisher. */
const DEVELOPER = 'Zoe';
/** About 1.8 MB: what packing a sample folder makes. */
const PACKAGE_SIZE = 1_887_437;
const BUILD_FAILED = 'The build failed; see what the compiler wrote.';
const TARGET_MISSING =
  'Rust 1.100.1 has no wasm32-wasip3: rustup target add wasm32-wasip3 --toolchain 1.100.1';

const DEVELOPER_FOLDER = `${HOME}/Developer`;
const WEATHER_FOLDER = `${DEVELOPER_FOLDER}/weather-card`;
const QUOTA_FOLDER = `${DEVELOPER_FOLDER}/quota-radar`;
const WORD_COUNT_FOLDER = `${DEVELOPER_FOLDER}/word-count`;
const SDK_FOLDER = `${DEVELOPER_FOLDER}/sdk/rust/claude-manager-plugin`;

function devIdOf(slug: string): string {
  return pluginIdOf(`${DEV_PREFIX}${slug}`);
}

function iso(time: number): string {
  return new Date(time).toISOString();
}

// ── Manifests ──

/** What a folder's `cm-plugin.json` says, as far as the mock needs it. */
export interface DevManifest {
  slug: string;
  name: string;
  version: string;
  kind: PluginKind;
  abilities: PluginAbilities;
}

function abilityOf(scope: string, text: string, host: string | null = null): PluginAbility {
  return { scope, host, text, why: null };
}

function seeing(scope: string): PluginAbility {
  return abilityOf(scope, SEES[scope]?.['zh-TW'] ?? scope);
}

function doing(scope: string): PluginAbility {
  return abilityOf(scope, DOES[scope]?.['zh-TW'] ?? scope);
}

function connecting(host: string): PluginAbility {
  return abilityOf('network', connectSentence(host)['zh-TW'], host);
}

function weatherAbilities(): PluginAbilities {
  return { sees: [], does: [doing('notify')], connects: [connecting('api.open-meteo.com')] };
}

/** The store's 額度雷達, notifications included. */
function quotaRadarAbilities(): PluginAbilities {
  const sample = sampleBySlug('quota-radar');
  if (sample) return abilitiesOf(sample, 'zh-TW');
  return { sees: [seeing('accounts.read')], does: [doing('notify')], connects: [] };
}

/** What a new folder asks for: one thing of each kind. */
function newAbilities(): PluginAbilities {
  return {
    sees: [seeing('accounts.read')],
    does: [doing('notify')],
    connects: [connecting('api.example.com')],
  };
}

function lastPartOf(folder: string): string {
  return folder.split(/[\\/]/).filter(Boolean).at(-1) ?? '';
}

function slugOf(folder: string): string {
  const words = lastPartOf(folder)
    .toLowerCase()
    .split(/[^a-z0-9]+/);
  return words.filter(Boolean).join('-') || 'plugin';
}

/** `Mobile App` for `mobile-app`. */
function nameOf(slug: string): string {
  const words = slug.split('-').filter(Boolean);
  return words.map((word) => `${word.charAt(0).toUpperCase()}${word.slice(1)}`).join(' ');
}

/** The manifest in a folder: a sample's own, or else a new app named after the folder. */
export function manifestOf(folder: string): DevManifest {
  const slug = slugOf(folder);
  switch (slug) {
    case 'weather-card':
      return {
        slug,
        name: '天氣卡片',
        version: '0.3.0',
        kind: 'app',
        abilities: weatherAbilities(),
      };
    case 'quota-radar':
      return {
        slug,
        name: '額度雷達',
        version: '1.5.0',
        kind: 'account',
        abilities: quotaRadarAbilities(),
      };
    default:
      return {
        slug,
        name: nameOf(slug),
        version: '0.1.0',
        kind: 'app',
        abilities: newAbilities(),
      };
  }
}

/** How building a folder ends, by its name; the mock's folder picker offers each in turn. */
export type DevOutcome = 'notAPlugin' | 'toolchain' | 'compiler' | 'builds';

export function outcomeOf(folder: string): DevOutcome {
  switch (lastPartOf(folder)) {
    case 'thesis':
      return 'notAPlugin';
    case 'word-count':
      return 'toolchain';
    case 'design-system':
      return 'compiler';
    default:
      return 'builds';
  }
}

/** What `next` may do that `current` may not. */
export function addedAbilities(next: PluginAbilities, current: PluginAbilities): PluginAbilities {
  const isNew = (wanted: PluginAbility, list: readonly PluginAbility[]) =>
    !list.some((other) => other.scope === wanted.scope && other.host === wanted.host);
  return {
    sees: next.sees.filter((item) => isNew(item, current.sees)),
    does: next.does.filter((item) => isNew(item, current.does)),
    connects: next.connects.filter((item) => isNew(item, current.connects)),
  };
}

export function isNothing(abilities: PluginAbilities): boolean {
  return abilities.sees.length + abilities.does.length + abilities.connects.length === 0;
}

// ── What the tools write ──

export const FETCH_LINES = [
  '    Updating crates.io index',
  '  Downloaded wit-bindgen v0.46.0',
  '  Downloaded serde v1.0.219',
];

/** What cargo writes while it compiles a folder. */
export function cargoLines(folder: string, manifest: DevManifest): string[] {
  return [
    '   Compiling proc-macro2 v1.0.101',
    '   Compiling serde v1.0.219',
    '   Compiling wit-bindgen v0.46.0',
    `   Compiling claude-manager-plugin v0.1.0 (${SDK_FOLDER})`,
    `   Compiling ${manifest.slug} v${manifest.version} (${folder})`,
  ];
}

/** `?dev=building`: what cargo writes, over and over, while weather-card compiles. */
export const BUILDING_LINES = [
  '   Compiling serde v1.0.219',
  '   Compiling serde_json v1.0.145',
  '   Compiling wit-bindgen-rt v0.46.0',
  '   Compiling wit-bindgen v0.46.0',
  '   Compiling chrono v0.4.42',
  `   Compiling claude-manager-plugin v0.1.0 (${SDK_FOLDER})`,
  `   Compiling weather-card v0.3.0 (${WEATHER_FOLDER})`,
];

// ── Problems ──

/** Why a build stopped: its main problem, what was found on the way, and the tools' last lines. */
export interface DevFailure {
  error: DevProblem;
  found: DevProblem[];
  log: string | null;
}

function problem(code: string, message: string): DevProblem {
  return { code, severity: 'error', message, file: null, line: null, column: null };
}

function compiled(
  severity: DevSeverity,
  message: string,
  file: string,
  line: number,
  column: number,
): DevProblem {
  return { code: 'compiler', severity, message, file, line, column };
}

/** The app's own finding, before any tool ran: nothing for the log. */
export function notAPluginFailure(folder: string): DevFailure {
  return {
    error: problem('not_a_plugin', `No cm-plugin.json in ${folder}.`),
    found: [],
    log: null,
  };
}

export function toolchainFailure(folder: string): DevFailure {
  return {
    error: problem('rust_target_missing', TARGET_MISSING),
    found: [],
    log: [
      `cm-plugin fetch ${folder}`,
      '  rustc 1.100.1 (aarch64-apple-darwin)',
      '  installed targets: aarch64-apple-darwin',
      TARGET_MISSING,
    ].join('\n'),
  };
}

/** What the compiler said about a folder that does not compile. */
export function compilerFailure(folder: string, manifest: DevManifest): DevFailure {
  return manifest.slug === 'weather-card'
    ? weatherCardFailure(folder, manifest.version)
    : missingValueFailure(folder, manifest);
}

function weatherCardFailure(folder: string, version: string): DevFailure {
  const lib = `${folder}/src/lib.rs`;
  const forecast = `${folder}/src/forecast.rs`;
  return {
    error: problem('build_failed', BUILD_FAILED),
    found: [
      compiled('error', 'mismatched types: expected `u32`, found `&str`', lib, 42, 17),
      compiled('warning', 'unused variable: `unit`', forecast, 18, 9),
    ],
    log: [
      '   Compiling serde v1.0.219',
      `   Compiling claude-manager-plugin v0.1.0 (${SDK_FOLDER})`,
      `   Compiling weather-card v${version} (${folder})`,
      'error[E0308]: mismatched types',
      '  --> src/lib.rs:42:17',
      '   |',
      '42 |     hours_ahead("24")',
      '   |     ----------- ^^^^ expected `u32`, found `&str`',
      '   |     |',
      '   |     arguments to this function are incorrect',
      '',
      'warning: unused variable: `unit`',
      '  --> src/forecast.rs:18:9',
      '   |',
      '18 |     let unit = settings.unit();',
      '   |         ^^^^ help: if this is intentional, prefix it with an underscore: `_unit`',
      '',
      'For more information about this error, try `rustc --explain E0308`.',
      'warning: `weather-card` (lib) generated 1 warning',
      'error: could not compile `weather-card` (lib) due to 1 previous error; 1 warning emitted',
    ].join('\n'),
  };
}

function missingValueFailure(folder: string, manifest: DevManifest): DevFailure {
  const { slug, version } = manifest;
  const tokens = `${folder}/src/tokens.rs`;
  const lib = `${folder}/src/lib.rs`;
  return {
    error: problem('build_failed', BUILD_FAILED),
    found: [
      compiled('error', 'cannot find value `radius` in this scope', tokens, 27, 5),
      compiled('warning', 'unused import: `std::fmt`', lib, 3, 5),
    ],
    log: [
      '   Compiling serde v1.0.219',
      `   Compiling ${slug} v${version} (${folder})`,
      'error[E0425]: cannot find value `radius` in this scope',
      '  --> src/tokens.rs:27:5',
      '   |',
      '27 |     radius * 2.0',
      '   |     ^^^^^^ not found in this scope',
      '',
      'warning: unused import: `std::fmt`',
      ' --> src/lib.rs:3:5',
      '  |',
      '3 | use std::fmt;',
      '  |     ^^^^^^^^',
      '',
      'For more information about this error, try `rustc --explain E0425`.',
      `warning: \`${slug}\` (lib) generated 1 warning`,
      `error: could not compile \`${slug}\` (lib) due to 1 previous error; 1 warning emitted`,
    ].join('\n'),
  };
}

// ── Plugins loaded from folders ──

/** A plugin loaded from a folder: as developer mode tells it, and as `plugin.list` has it. */
export interface DevLoaded {
  dev: DevPlugin;
  installed: InstalledPlugin;
}

export function loadedOf(
  manifest: DevManifest,
  folder: string,
  build: number,
  loadedAt: string,
  accounts: string[],
): DevLoaded {
  const { slug, name, version, kind, abilities } = manifest;
  const id = devIdOf(slug);
  return {
    dev: {
      id,
      slug,
      name,
      folder,
      autoReload: true,
      version,
      build,
      loadedAt,
      lastBuild: null,
      waiting: null,
    },
    installed: {
      id,
      slug: `${DEV_PREFIX}${slug}`,
      name,
      version,
      build,
      kind,
      native: false,
      tier: 'regular',
      publisher: DEVELOPER,
      enabled: true,
      state: 'running',
      blocked: null,
      accounts: kind === 'account' ? [...accounts] : [],
      folders: [],
      abilities,
      placements: [{ id: 'main', place: 'sidebar', entry: 'ui/index.html', title: name }],
      update: null,
      maintenance: false,
      installedAt: loadedAt,
      updatedAt: loadedAt,
      dev: { slug, folder },
    },
  };
}

/** 天氣卡片, the fourth build of its folder, loaded 6 minutes ago. */
export function weatherCard(now: number): DevLoaded {
  return loadedOf(manifestOf(WEATHER_FOLDER), WEATHER_FOLDER, 4, iso(now - 6 * MINUTE), []);
}

/** 額度雷達 from its folder, next to the store's; it runs a build from before notifications. */
export function devQuotaRadar(now: number): DevLoaded {
  const manifest = manifestOf(QUOTA_FOLDER);
  const loaded = loadedOf(manifest, QUOTA_FOLDER, 7, iso(now - 25 * MINUTE), [ids.work]);
  const { abilities } = manifest;
  loaded.installed.abilities = {
    ...abilities,
    does: abilities.does.filter((item) => item.scope !== 'notify'),
  };
  return loaded;
}

// ── Builds ──

export function newBuild(
  id: number,
  folder: string,
  plugin: string | null,
  startedAt: string,
): DevBuild {
  return {
    id,
    folder,
    plugin,
    automatic: false,
    state: 'running',
    step: 'check',
    steps: [],
    startedAt,
    finishedAt: null,
    slug: null,
    version: null,
    line: null,
    problems: [],
    error: null,
    log: null,
  };
}

/** Ends `build` with `failure`; as in the daemon, `problems` leaves out the main error. */
export function endFailed(build: DevBuild, failure: DevFailure, finishedAt: string): DevBuild {
  build.state = 'failed';
  build.finishedAt = finishedAt;
  build.line = null;
  build.error = failure.error;
  build.problems = [...failure.found];
  build.log = failure.log;
  return build;
}

/** `?dev=building`: weather-card's first load, compiling. */
export function compilingBuild(now: number): DevBuild {
  return {
    ...newBuild(1, WEATHER_FOLDER, null, iso(now - 14 * SECOND)),
    step: 'build',
    steps: [
      { step: 'check', millis: 412 },
      { step: 'fetch', millis: 2380 },
    ],
    slug: 'weather-card',
    version: '0.3.0',
    line: BUILDING_LINES[0] ?? null,
  };
}

/** `?dev=failed`: weather-card changed and was built again by itself, which does not compile. */
export function weatherCardBuildFailed(now: number, plugin: string): DevBuild {
  const startedAt = now - 4 * MINUTE;
  const manifest = { ...manifestOf(WEATHER_FOLDER), version: '0.3.1' };
  const build: DevBuild = {
    ...newBuild(2, WEATHER_FOLDER, plugin, iso(startedAt)),
    automatic: true,
    step: 'build',
    steps: [
      { step: 'check', millis: 351 },
      { step: 'fetch', millis: 1204 },
    ],
    slug: manifest.slug,
    version: manifest.version,
  };
  return endFailed(build, compilerFailure(WEATHER_FOLDER, manifest), iso(startedAt + 6_100));
}

/** `?dev=failed`: word-count's first load, stopped for want of the WebAssembly target. */
export function wordCountBuildFailed(now: number): DevBuild {
  const startedAt = now - 2 * MINUTE;
  const build: DevBuild = {
    ...newBuild(3, WORD_COUNT_FOLDER, null, iso(startedAt)),
    step: 'fetch',
    steps: [{ step: 'check', millis: 388 }],
    slug: 'word-count',
    version: '0.1.0',
  };
  return endFailed(build, toolchainFailure(WORD_COUNT_FOLDER), iso(startedAt + 1_200));
}

/** `?dev=running`: the build of 額度雷達 that runs, made by itself after a change in its folder. */
export function quotaRadarBuild(plugin: DevPlugin): DevBuild {
  const steps: DevStepTime[] = [
    { step: 'check', millis: 365 },
    { step: 'fetch', millis: 812 },
    { step: 'build', millis: 9_416 },
    { step: 'pack', millis: 471 },
    { step: 'install', millis: 638 },
  ];
  const finishedAt = Date.parse(plugin.loadedAt);
  const took = steps.reduce((total, step) => total + step.millis, 0);
  return {
    ...newBuild(7, plugin.folder, plugin.id, iso(finishedAt - took)),
    automatic: true,
    state: 'succeeded',
    step: 'install',
    steps,
    finishedAt: iso(finishedAt),
    slug: plugin.slug,
    version: plugin.version,
  };
}

// ── Install panels ──

/** The install panel for `build` of a folder with `manifest`, as the `pluginBuild`th build. */
export function previewOf(
  manifest: DevManifest,
  build: DevBuild,
  pluginBuild: number,
  added: PluginAbilities,
  replaces: string | null,
): DevPreview {
  return {
    plugin: {
      id: devIdOf(manifest.slug),
      slug: `${DEV_PREFIX}${manifest.slug}`,
      language: 'zh-TW',
      name: manifest.name,
      icon: null,
      publisher: DEVELOPER,
      tier: 'regular',
      version: manifest.version,
      build: pluginBuild,
      kind: manifest.kind,
      native: false,
      minApp: '0.1.0',
      support: 'supported',
      size: PACKAGE_SIZE,
      abilities: manifest.abilities,
      blocked: null,
      package: `dev-package:${build.id}`,
    },
    folder: build.folder,
    added,
    replaces,
  };
}
