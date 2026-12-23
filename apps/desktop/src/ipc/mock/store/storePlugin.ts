import type { Methods } from '../../methods';
import type { PluginImage, StorePluginPage, StoreReleaseNotes, StoreStatus } from '../../types';
import { developerAvatarOf } from './developerAvatar';
import { sampleIcon } from './icons';
import { iconSvg, screenshotSvg } from './images';
import { notesOf, pageOf, sampleBySlug } from './model';
import { PUBLISHERS, type SamplePublisher } from './samples';
import { type MockStoreState, storeFailure } from './state';

/** A plugin the store took down, to see that page's own state. */
const DELISTED = 'old-plugin';

/**
 * `store.status`: open unless `closed`, installable unless `notInstallable`, and answered for
 * whoever is signed in unless `unanswered`.
 */
export function storeStatus(state: MockStoreState) {
  return (): StoreStatus => {
    const { flags } = state;
    const isAnswered = !flags.has('unanswered') && state.isSignedIn();
    return {
      open: !flags.has('closed') && !flags.has('unanswered'),
      ...(isAnswered ? { isAnswered } : {}),
      installable: !flags.has('notInstallable'),
    };
  };
}

/** `store.plugin`: a plugin's whole page in the asked language. */
export function storePlugin(state: MockStoreState) {
  return async ({
    slug,
    language,
  }: Methods['store.plugin']['params']): Promise<StorePluginPage> => {
    await state.answer(320);
    if (slug === DELISTED) throw storeFailure('plugin_unavailable', { reason: 'delisted' });
    const sample = sampleBySlug(slug);
    if (!sample) throw storeFailure('not_found', { what: 'plugin', reference: slug });
    const here = state.find(slug)?.version ?? null;
    return pageOf(
      sample,
      state.languageOf(language),
      state.runtime.now(),
      here,
      state.numbersOf(sample),
    );
  };
}

/** `store.releaseNotes`: what changed in one version, as the update panel shows it. */
export function storeReleaseNotes(state: MockStoreState) {
  return async ({
    slug,
    version,
    language,
  }: Methods['store.releaseNotes']['params']): Promise<StoreReleaseNotes> => {
    await state.answer(160);
    const sample = sampleBySlug(slug);
    if (!sample) throw storeFailure('not_found', { what: 'plugin', reference: slug });
    return { version, notes: notesOf(sample, version, state.languageOf(language)) };
  };
}

function avatarOf(path: string): string | null {
  const own = developerAvatarOf(path);
  if (own) return own;
  const id = /^avatars\/([a-z0-9-]+)\.svg$/.exec(path)?.[1];
  const publisher: SamplePublisher | undefined =
    id && Object.hasOwn(PUBLISHERS, id) ? PUBLISHERS[id as keyof typeof PUBLISHERS] : undefined;
  return publisher?.avatar ? iconSvg(...publisher.avatar) : null;
}

/** `store.image`: the stand-in pictures, screenshots a little slower than icons. */
export function storeImage(state: MockStoreState) {
  return async ({ path }: Methods['store.image']['params']): Promise<PluginImage> => {
    const avatar = avatarOf(path);
    if (avatar) {
      await state.pause(120 * (state.flags.has('slow') ? 6 : 1));
      return { dataUrl: avatar };
    }
    const icon = /^icons\/([a-z0-9-]+)\.svg$/.exec(path);
    const shot = /^shots\/([a-z0-9-]+)\/(\d+)\.svg$/.exec(path);
    const sample = sampleBySlug(icon?.[1] ?? shot?.[1] ?? '');
    await state.pause((shot ? 380 : 90) * (state.flags.has('slow') ? 6 : 1));
    if (!sample) throw storeFailure('not_found', { what: 'image', reference: path });
    const dataUrl = icon ? sampleIcon(sample.slug) : null;
    if (dataUrl) return { dataUrl };
    if (shot) return { dataUrl: screenshotSvg(sample.look[0], Number(shot[2]) - 1) };
    throw storeFailure('not_found', { what: 'image', reference: path });
  };
}
