import {
  type InfiniteData,
  type QueryClient,
  type QueryKey,
  useInfiniteQuery,
  useMutation,
  useMutationState,
  useQueryClient,
} from '@tanstack/react-query';
import { useRef } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import type {
  StoreComment,
  StoreCommentLikes,
  StoreCommentPage,
  StoreCommentSort,
  StoreMember,
} from '@/ipc/types';
import { storeKeys } from '../data/storeKeys';
import { communityKeys } from './communityKeys';

type Pages = InfiniteData<StoreCommentPage, string | null>;

function firstOfEach(pages: Pages): StoreComment[] {
  const seen = new Set<string>();
  const comments: StoreComment[] = [];
  for (const comment of pages.pages.flatMap((page) => page.items)) {
    if (seen.has(comment.id)) continue;
    seen.add(comment.id);
    comments.push(comment);
  }
  return comments;
}

function useCommentPages(
  queryKey: QueryKey,
  query: { slug: string; sort?: StoreCommentSort; root?: string },
  isEnabled: boolean,
) {
  const client = useDaemon();
  return useInfiniteQuery({
    queryKey,
    queryFn: ({ pageParam }) =>
      client.call('store.comments', pageParam ? { ...query, cursor: pageParam } : query),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.next,
    enabled: isEnabled,
    retry: false,
    select: firstOfEach,
  });
}

/** First-level comments, the pinned one first; one each, however the pages overlap. */
export function useComments(slug: string, sort: StoreCommentSort) {
  return useCommentPages(communityKeys.comments(slug, sort), { slug, sort }, true);
}

/** The replies under a first-level comment, oldest first, once its thread is open. */
export function useReplies(slug: string, root: string, isOpen: boolean) {
  return useCommentPages(communityKeys.replies(slug, root), { slug, root }, isOpen);
}

/** Changes a comment wherever a list of the plugin's comments or replies holds it. */
function patchComments(
  cache: QueryClient,
  slug: string,
  change: (
    comments: StoreComment[],
    kind: 'comments' | 'replies',
    root: string | null,
  ) => StoreComment[],
): void {
  for (const [key, data] of cache.getQueriesData<Pages>({ queryKey: communityKeys.all(slug) })) {
    const kind = key[3];
    if (!data || (kind !== 'comments' && kind !== 'replies')) continue;
    const root = kind === 'replies' ? String(key[4]) : null;
    cache.setQueryData<Pages>(key, {
      ...data,
      pages: data.pages.map((page) => ({ ...page, items: change(page.items, kind, root) })),
    });
  }
}

function snapshot(cache: QueryClient, slug: string) {
  return cache.getQueriesData<unknown>({ queryKey: communityKeys.all(slug) });
}

function restore(cache: QueryClient, saved: ReturnType<typeof snapshot>) {
  for (const [key, data] of saved) cache.setQueryData(key, data);
}

/** What a comment being sent says, shown in place until the store answers. */
export interface CommentDraft {
  text: string;
  /** The comment or reply it answers. */
  parent?: StoreComment;
}

const addKey = (slug: string) => [...communityKeys.all(slug), 'add'] as const;

/** The plugin's page counts its comments too: it reads them again once one comes or goes. */
function recount(cache: QueryClient, slug: string): void {
  void cache.invalidateQueries({ queryKey: storeKeys.pluginPages(slug) });
}

/** Sends a comment or reply. While it is on its way it shows from `usePendingComments`. */
export function useAddComment(
  slug: string,
  onError: (error: unknown, draft: CommentDraft) => void,
) {
  const client = useDaemon();
  const cache = useQueryClient();
  return useMutation({
    mutationKey: addKey(slug),
    mutationFn: ({ text, parent }: CommentDraft) =>
      client.call('store.addComment', parent ? { slug, text, parent: parent.id } : { slug, text }),
    onSuccess: (comment) => {
      recount(cache, slug);
      if (comment.root === null) {
        // Newest first under 「最新」; under 「熱門」 it shows at the top until the list is read again.
        patchComments(cache, slug, (items, kind) => {
          if (kind !== 'comments' || items.some((item) => item.id === comment.id)) return items;
          const pinned = items.filter((item) => item.pinned);
          return [...pinned, comment, ...items.filter((item) => !item.pinned)];
        });
        return;
      }
      patchComments(cache, slug, (items, kind, root) => {
        if (kind === 'replies') {
          return root === comment.root && !items.some((item) => item.id === comment.id)
            ? [...items, comment]
            : items;
        }
        return items.map((item) =>
          item.id === comment.root
            ? {
                ...item,
                replies: item.replies + 1,
                authorReplied: item.authorReplied || (comment.author?.isAuthor ?? false),
              }
            : item,
        );
      });
      // Only the last page of a thread gains the reply; a thread read halfway shows it on its end.
      const replies = cache.getQueryData<Pages>(communityKeys.replies(slug, comment.root));
      if (replies?.pages.at(-1)?.next) {
        void cache.invalidateQueries({ queryKey: communityKeys.replies(slug, comment.root) });
      }
    },
    onError: (error, draft) => onError(error, draft),
  });
}

export interface PendingComment {
  text: string;
  root: string | null;
  replyTo: StoreMember | null;
  submittedAt: number;
}

/** Comments sent and not yet answered, oldest first. */
export function usePendingComments(slug: string): PendingComment[] {
  return useMutationState({
    filters: { mutationKey: addKey(slug), status: 'pending' },
    select: (mutation) => {
      const draft = mutation.state.variables as CommentDraft;
      const parent = draft.parent;
      return {
        text: draft.text,
        root: parent ? (parent.root ?? parent.id) : null,
        replyTo:
          parent?.root && parent.author ? { id: parent.author.id, name: parent.author.name } : null,
        submittedAt: mutation.state.submittedAt,
      };
    },
  });
}

/** Deletes the person's own comment at once; the store keeps a first-level one's replies. */
export function useRemoveComment(slug: string, onError: (error: unknown) => void) {
  const client = useDaemon();
  const cache = useQueryClient();
  return useMutation({
    mutationFn: (comment: StoreComment) =>
      client.call('store.removeComment', { comment: comment.id }),
    onMutate: async (comment) => {
      await cache.cancelQueries({ queryKey: communityKeys.all(slug) });
      const saved = snapshot(cache, slug);
      patchComments(cache, slug, (items) =>
        items.flatMap((item): StoreComment[] => {
          if (item.id === comment.root)
            return [{ ...item, replies: Math.max(0, item.replies - 1) }];
          if (item.id !== comment.id) return [item];
          if (item.root === null && item.replies > 0) {
            return [
              {
                ...item,
                state: 'removed',
                author: null,
                text: null,
                mine: false,
                likes: 0,
                liked: false,
              },
            ];
          }
          return [];
        }),
      );
      return { saved };
    },
    onSuccess: () => recount(cache, slug),
    onError: (error, _comment, context) => {
      if (context) restore(cache, context.saved);
      onError(error);
    },
  });
}

/**
 * Likes and unlikes at once. Presses that come while the store is answering only change what is
 * wanted; the last one wins. A refusal puts the count back as it was before the presses.
 */
export function useLikeComment(slug: string, onError: (error: unknown) => void) {
  const client = useDaemon();
  const cache = useQueryClient();
  const inFlight = useRef(new Map<string, { wanted: boolean; before: StoreCommentLikes }>());

  const show = (id: string, likes: StoreCommentLikes) =>
    patchComments(cache, slug, (items) =>
      items.map((item) => (item.id === id ? { ...item, ...likes } : item)),
    );

  const send = async (id: string, liked: boolean): Promise<void> => {
    try {
      const answer = await client.call('store.likeComment', { comment: id, liked });
      const entry = inFlight.current.get(id);
      if (entry && entry.wanted !== answer.liked) return send(id, entry.wanted);
      inFlight.current.delete(id);
      show(id, answer);
    } catch (error) {
      const entry = inFlight.current.get(id);
      inFlight.current.delete(id);
      if (entry) show(id, entry.before);
      onError(error);
    }
  };

  return (comment: StoreComment) => {
    const wanted = !comment.liked;
    show(comment.id, { liked: wanted, likes: Math.max(0, comment.likes + (wanted ? 1 : -1)) });
    const entry = inFlight.current.get(comment.id);
    if (entry) {
      entry.wanted = wanted;
      return;
    }
    inFlight.current.set(comment.id, {
      wanted,
      before: { likes: comment.likes, liked: comment.liked },
    });
    void send(comment.id, wanted);
  };
}
