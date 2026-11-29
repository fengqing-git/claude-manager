import { type QueryClient, useMutation, useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { SharePage, SharePages } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { showToast } from '@/ui/Toast';
import { type ExpiryChoice, expiryFrom, statusAfter } from './pageText';

/** Every change to a page shares this key, so answers can tell whether another is on its way. */
const CHANGE = ['sharePage.change'] as const;

type Change = { page: SharePage } & (
  | { kind: 'enabled'; enabled: boolean }
  | { kind: 'expiry'; expiresAt: string | null }
);

function writePage(cache: QueryClient, id: string, update: (page: SharePage) => SharePage) {
  cache.setQueryData<SharePages>(
    queryKeys.sharePages,
    (data) =>
      data && { ...data, pages: data.pages.map((page) => (page.id === id ? update(page) : page)) },
  );
}

/** Takes a page out of the list and out of the allowance at once. */
export function forgetPage(cache: QueryClient, id: string) {
  cache.setQueryData<SharePages>(queryKeys.sharePages, (data) => {
    const page = data?.pages.find((entry) => entry.id === id);
    if (!data || !page) return data;
    return {
      pages: data.pages.filter((entry) => entry.id !== id),
      usage: {
        ...data.usage,
        pages: Math.max(0, data.usage.pages - 1),
        bytes: Math.max(0, data.usage.bytes - page.bytes),
      },
    };
  });
}

/**
 * Turning a link off or on and changing when it expires show at once and are put back when the
 * server refuses. A page that turns out to be gone leaves the list with a word why.
 */
export function useSharePageActions() {
  const { t } = useTranslation();
  const client = useDaemon();
  const cache = useQueryClient();
  const format = useFormat();
  const showError = useErrorToast();

  const othersPending = (id: string) =>
    cache.isMutating({
      mutationKey: CHANGE,
      predicate: (mutation) => (mutation.state.variables as Change | undefined)?.page.id === id,
    });

  const change = useMutation<SharePage, Error, Change, { previous: SharePage | undefined }>({
    mutationKey: CHANGE,
    mutationFn: (variables) =>
      variables.kind === 'enabled'
        ? client.call('sharePage.setEnabled', { id: variables.page.id, enabled: variables.enabled })
        : client.call('sharePage.setExpiry', {
            id: variables.page.id,
            expiresAt: variables.expiresAt,
          }),
    async onMutate(variables) {
      // A list on its way would put the old state back over this one.
      await cache.cancelQueries({ queryKey: queryKeys.sharePages });
      const previous = cache
        .getQueryData<SharePages>(queryKeys.sharePages)
        ?.pages.find((page) => page.id === variables.page.id);
      writePage(cache, variables.page.id, (page) => {
        const next =
          variables.kind === 'enabled'
            ? { ...page, enabled: variables.enabled }
            : { ...page, expiresAt: variables.expiresAt };
        return { ...next, status: statusAfter(next, Date.now()) };
      });
      return { previous };
    },
    onSuccess(result, variables) {
      // Another change of the same page still on its way would flicker back; its answer wins.
      if (othersPending(result.id) <= 1) writePage(cache, result.id, () => result);
      if (variables.kind === 'expiry') {
        showToast({
          tone: 'success',
          title: result.expiresAt
            ? t('sharePages.expiry.changed', {
                title: result.title,
                date: format.clock(result.expiresAt),
              })
            : t('sharePages.expiry.changedNever', { title: result.title }),
        });
      }
    },
    onError(error, variables, context) {
      const apiError = toApiError(error);
      if (apiError.code === 'not_found') {
        forgetPage(cache, variables.page.id);
        showToast({
          tone: 'warn',
          title: t('sharePages.errors.goneTitle', { title: variables.page.title }),
          description: t('sharePages.errors.goneHint'),
        });
        return;
      }
      if (context?.previous && othersPending(variables.page.id) <= 1) {
        const { previous } = context;
        writePage(cache, variables.page.id, () => previous);
      }
      showError(apiError);
    },
    onSettled(_result, _error, variables) {
      if (othersPending(variables.page.id) <= 1) {
        void cache.invalidateQueries({ queryKey: queryKeys.sharePages });
      }
    },
  });

  return {
    setEnabled: (page: SharePage, enabled: boolean) =>
      change.mutate({ kind: 'enabled', page, enabled }),
    setExpiry: (page: SharePage, choice: ExpiryChoice) =>
      change.mutate({ kind: 'expiry', page, expiresAt: expiryFrom(choice, Date.now()) }),
  };
}

/** Deletes a page once the person confirmed it; one already gone counts as deleted. */
export function useDeleteSharePage(options: { onDeleted: (page: SharePage) => void }) {
  const client = useDaemon();
  const cache = useQueryClient();
  return useMutation<null, Error, SharePage>({
    mutationKey: ['sharePage.delete'],
    mutationFn: async (page) => {
      try {
        return await client.call('sharePage.delete', { id: page.id });
      } catch (error) {
        if (toApiError(error).code === 'not_found') return null;
        throw error;
      }
    },
    onSuccess(_result, page) {
      forgetPage(cache, page.id);
      options.onDeleted(page);
    },
    onSettled() {
      void cache.invalidateQueries({ queryKey: queryKeys.sharePages });
    },
  });
}
