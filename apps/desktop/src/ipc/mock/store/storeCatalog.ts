import type { Methods } from '../../methods';
import type { StoreCatalog, StoreCatalogSort } from '../../types';
import { ALL_SAMPLES, listedAtOf, listingOf, type StoreNumbers } from './model';
import { FEATURED, PUBLISHERS, type Sample } from './samples';
import { type MockStoreState, storeFailure } from './state';

const PAGE = 24;

function matches(sample: Sample, words: readonly string[]): boolean {
  const haystack = [...sample.name, ...sample.summary, ...PUBLISHERS[sample.by].name]
    .join(' ')
    .toLowerCase();
  return words.every((word) => haystack.includes(word));
}

type Order = (a: Sample, b: Sample) => number;

/** The store's three orders, each settled by the slug as the store settles by id. */
function orderOf(
  sort: StoreCatalogSort,
  now: number,
  numbersOf: (sample: Sample) => StoreNumbers,
): Order {
  const bySlug: Order = (a, b) => a.slug.localeCompare(b.slug);
  if (sort === 'new') return (a, b) => listedAtOf(b, now) - listedAtOf(a, now) || bySlug(a, b);
  if (sort === 'rating') {
    return (a, b) => {
      const [x, y] = [numbersOf(a).rating, numbersOf(b).rating];
      if (x.average === null || y.average === null) {
        return Number(x.average === null) - Number(y.average === null) || bySlug(a, b);
      }
      return y.average - x.average || y.count - x.count || bySlug(a, b);
    };
  }
  return (a, b) => b.installs - a.installs || bySlug(a, b);
}

/** `store.catalog`: 24 at a time in the asked order, most installed first by default. */
export function storeCatalog(state: MockStoreState) {
  return async (query: Methods['store.catalog']['params']): Promise<StoreCatalog> => {
    const offset = query.cursor ? Number.parseInt(query.cursor, 10) : 0;
    await state.answer(offset > 0 ? 520 : 260);
    if (offset > 0 && state.flags.has('failMore')) throw storeFailure('server_unreachable');
    const language = state.languageOf(query.language);
    const words = (query.q ?? '').trim().toLowerCase().split(/\s+/).filter(Boolean);
    const now = state.runtime.now();
    const found = ALL_SAMPLES.filter(
      (sample) =>
        !state.flags.has('empty') &&
        (words.length === 0 || matches(sample, words)) &&
        (!query.category || sample.categories.includes(query.category)) &&
        (!query.kind || sample.kind === query.kind) &&
        (!query.publisher || sample.by === query.publisher),
    ).sort(orderOf(query.sort ?? 'popular', now, (sample) => state.numbersOf(sample)));
    const listing = (sample: Sample) =>
      listingOf(
        sample,
        language,
        now,
        state.find(sample.slug) !== undefined,
        state.numbersOf(sample),
      );
    const isPlain =
      offset === 0 && !words.length && !query.category && !query.kind && !query.publisher;
    const next = offset + PAGE < found.length ? String(offset + PAGE) : null;
    return {
      language,
      items: found.slice(offset, offset + PAGE).map(listing),
      next,
      total: found.length,
      // The featured shelf and the total don't follow the order.
      featured: isPlain
        ? FEATURED.flatMap((slug) => found.filter((sample) => sample.slug === slug)).map(listing)
        : [],
    };
  };
}
