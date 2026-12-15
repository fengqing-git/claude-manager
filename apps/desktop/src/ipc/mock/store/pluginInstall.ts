import type { Methods } from '../../methods';
import type { PluginPhase, PluginPreview } from '../../types';
import { abilitiesOf, iconPathOf, idOf, publisherOf, sampleBySlug, textIn } from './model';
import type { Sample } from './samples';
import { type MockStoreState, storeFailure } from './state';

const TICK = 250;
const BLOCK_REASON = [
  '這個版本會讓部分帳號無法啟動，已暫停提供。',
  'This version keeps some accounts from starting and was withdrawn.',
] as const;

/** The signed package's checksum as the preview hands it on; a republished build changes it. */
function packageOf(state: MockStoreState, sample: Sample): string {
  const build = state.republished.has(sample.slug) ? 41 : 40;
  let hash = 0;
  for (const char of `${sample.slug}#${build}`) hash = (hash * 31 + char.charCodeAt(0)) >>> 0;
  return hash.toString(16).padStart(8, '0').repeat(8);
}

function knownSample(slug: string): Sample {
  const sample = sampleBySlug(slug);
  if (!sample) throw storeFailure('not_found', { what: 'plugin', reference: slug });
  return sample;
}

/**
 * Walks an install through its phases, a progress report every quarter second; `check` throws
 * once `plugin.cancel` has stopped it.
 */
async function runPhases(
  state: MockStoreState,
  sample: Sample,
  shouldFail: boolean,
  check: () => void,
) {
  const total = sample.kilobytes * 1024;
  const pace = state.flags.has('slow') ? 3 : 1;
  const report = (phase: PluginPhase, received: number) =>
    state.runtime.emit({
      event: 'plugin.progress',
      data: { slug: sample.slug, phase, receivedBytes: received, totalBytes: total },
    });
  const step = async (ticks: number) => {
    for (let tick = 0; tick < ticks * pace; tick += 1) {
      await state.pause(TICK);
      check();
    }
  };
  const chunks = Math.max(4, Math.min(14, Math.round(sample.kilobytes / 220)));
  for (let chunk = 0; chunk <= chunks; chunk += 1) {
    report('downloading', Math.round((total * chunk) / chunks));
    await step(1);
  }
  report('verifying', total);
  await step(2);
  if (shouldFail) throw storeFailure('plugin_package_invalid', { reason: 'signature' });
  report('unpacking', total);
  await step(2);
  report('preparing', total);
  await step(1);
  report('starting', total);
  await step(2);
}

/** `plugin.preview`: what the signed package allows, in the asked language. */
export function pluginPreview(state: MockStoreState) {
  return async ({
    slug,
    language,
  }: Methods['plugin.preview']['params']): Promise<PluginPreview> => {
    await state.answer(600);
    if (state.flags.has('notInstallable')) throw storeFailure('unavailable');
    const sample = knownSample(slug);
    if (sample.maintenance && !state.find(slug)) throw storeFailure('plugin_maintenance');
    const asked = state.languageOf(language);
    const publisher = publisherOf(sample.by, asked);
    return {
      id: idOf(sample),
      slug,
      language: asked,
      name: textIn(sample.name, asked),
      icon: iconPathOf(sample),
      publisher: publisher.name,
      tier: publisher.tier,
      version: state.republished.has(slug) ? bumped(sample.version) : sample.version,
      build: state.republished.has(slug) ? 41 : 40,
      kind: sample.kind,
      native: false,
      minApp: sample.minApp ?? '0.1.56',
      support: sample.support ?? 'supported',
      size: sample.kilobytes * 1024,
      abilities: abilitiesOf(sample, asked),
      blocked: state.flags.has('blocked')
        ? { action: 'disable', reason: textIn(BLOCK_REASON, asked) }
        : null,
      package: packageOf(state, sample),
    };
  };
}

function bumped(version: string): string {
  const parts = version.split('.').map(Number);
  parts[2] = (parts[2] ?? 0) + 1;
  return parts.join('.');
}

/**
 * `plugin.install`: answers once the plugin runs, reporting `plugin.progress` meanwhile.
 * `plugin.cancel` stops it from the moment it is asked, before its first report too.
 */
export function pluginInstall(state: MockStoreState) {
  return async (params: Methods['plugin.install']['params']): Promise<null> => {
    if (state.plugins.isBusy(params.slug)) throw storeFailure('busy');
    let isStopped = false;
    const untrack = state.plugins.track(params.slug, () => {
      isStopped = true;
    });
    const check = () => {
      if (isStopped) throw storeFailure('cancelled');
    };
    try {
      await state.pause(120);
      check();
      if (state.flags.has('notInstallable')) throw storeFailure('unavailable');
      const sample = knownSample(params.slug);
      if (sample.kind === 'account' && params.accounts.length === 0) {
        throw storeFailure('invalid_request', { field: 'accounts' });
      }
      const folders = state.plugins.sharedFolders(params.folders ?? []);
      if (params.package !== packageOf(state, sample)) throw storeFailure('conflict');
      if (state.flags.has('conflict') && !state.republished.has(sample.slug)) {
        await state.pause(700);
        check();
        state.republished.add(sample.slug);
        throw storeFailure('conflict');
      }
      await runPhases(state, sample, state.flags.has('installFail'), check);
      const version = state.republished.has(sample.slug) ? bumped(sample.version) : sample.version;
      state.add(sample, version, params.accounts, { folders });
      return null;
    } finally {
      untrack();
    }
  };
}
