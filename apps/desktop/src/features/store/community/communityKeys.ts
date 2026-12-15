import type { StoreCommentSort } from '@/ipc/types';

/** Query keys of a plugin's ratings and comments, apart from the rest of the store's. */
export const communityKeys = {
  all: (slug: string) => ['store', 'community', slug] as const,
  rating: (slug: string) => ['store', 'community', slug, 'rating'] as const,
  reviews: (slug: string) => ['store', 'community', slug, 'reviews'] as const,
  comments: (slug: string, sort: StoreCommentSort) =>
    ['store', 'community', slug, 'comments', sort] as const,
  replies: (slug: string, root: string) => ['store', 'community', slug, 'replies', root] as const,
};
