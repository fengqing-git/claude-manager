import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { StoreOwnRating, StoreRatingState, StoreReview } from '@/ipc/types';
import { communityKeys } from './communityKeys';

/** The person's rating and everyone's, for one plugin. */
export function useRatingState(slug: string) {
  const client = useDaemon();
  return useQuery({
    queryKey: communityKeys.rating(slug),
    queryFn: () => client.call('store.rating', { slug }),
    retry: false,
  });
}

/** The counts and average once `before` is taken out and `after` put in; hidden ones don't count. */
function recount(
  state: StoreRatingState,
  before: StoreOwnRating | null,
  after: StoreOwnRating | null,
): StoreRatingState {
  const stars = [...state.rating.stars];
  while (stars.length < 5) stars.push(0);
  const shift = (rating: StoreOwnRating | null, by: number) => {
    if (!rating || rating.hidden) return;
    const index = rating.stars - 1;
    stars[index] = Math.max(0, (stars[index] ?? 0) + by);
  };
  shift(before, -1);
  shift(after, 1);
  const count = stars.reduce((sum, value) => sum + value, 0);
  const total = stars.reduce((sum, value, index) => sum + value * (index + 1), 0);
  return {
    ...state,
    mine: after,
    rating: { count, average: count > 0 ? Math.round((total / count) * 100) / 100 : null, stars },
  };
}

export interface RatingDraft {
  stars: number;
  text: string;
}

/**
 * Rates the plugin, replacing the person's rating whole, or takes it back. The pane changes at
 * once; when the store refuses, it goes back and `onError` hears why.
 */
export function useRateMutations(
  slug: string,
  onError: (error: unknown, draft: RatingDraft | null) => void,
) {
  const client = useDaemon();
  const cache = useQueryClient();
  const key = communityKeys.rating(slug);

  const optimistic = async (after: (before: StoreRatingState) => StoreOwnRating | null) => {
    await cache.cancelQueries({ queryKey: key, exact: true });
    const before = cache.getQueryData<StoreRatingState>(key);
    if (before) cache.setQueryData(key, recount(before, before.mine, after(before)));
    return { before };
  };
  const settle = (state: StoreRatingState) => {
    cache.setQueryData(key, state);
    void cache.invalidateQueries({ queryKey: communityKeys.reviews(slug) });
  };

  const save = useMutation({
    mutationFn: ({ stars, text }: RatingDraft) =>
      client.call('store.setRating', text ? { slug, stars, text } : { slug, stars }),
    onMutate: ({ stars, text }) =>
      optimistic((state) => {
        const now = new Date().toISOString();
        return {
          stars,
          text: text || null,
          hidden: state.mine?.hidden ?? false,
          createdAt: state.mine?.createdAt ?? now,
          updatedAt: now,
        };
      }),
    onSuccess: settle,
    onError: (error, draft, context) => {
      if (context?.before) cache.setQueryData(key, context.before);
      onError(error, draft);
    },
  });

  const remove = useMutation({
    mutationFn: () => client.call('store.removeRating', { slug }),
    onMutate: () => optimistic(() => null),
    onSuccess: settle,
    onError: (error, _variables, context) => {
      if (context?.before) cache.setQueryData(key, context.before);
      onError(error, null);
    },
  });

  return { save, remove };
}

/** The ratings with text, newest first; one per member, however the pages overlap. */
export function useReviews(slug: string, isEnabled = true) {
  const client = useDaemon();
  return useInfiniteQuery({
    queryKey: communityKeys.reviews(slug),
    queryFn: ({ pageParam }) =>
      client.call('store.ratings', pageParam ? { slug, cursor: pageParam } : { slug }),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.next,
    enabled: isEnabled,
    retry: false,
    select: (data) => {
      const seen = new Set<string>();
      const reviews: StoreReview[] = [];
      for (const review of data.pages.flatMap((page) => page.items)) {
        if (seen.has(review.user.id)) continue;
        seen.add(review.user.id);
        reviews.push(review);
      }
      return reviews;
    },
  });
}
