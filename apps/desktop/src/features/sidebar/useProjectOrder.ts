// The order of the account's projects as the person arranges it: shown at once, saved with the
// daemon, put back if the daemon refuses, and told to screen readers.
import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceId } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import type { ProjectGroup, SidebarTree } from './sidebarTree';
import { movedOrder } from './useProjectDrag';

export interface ProjectOrder {
  /** `projectKey`s, first to last. */
  order: readonly string[];
  /** The projects of `shown` in that order. */
  arranged(projects: readonly ProjectGroup[]): ProjectGroup[];
  arrange(next: string[], moved: string): void;
  /** Moves one project `by` places up (negative) or down. */
  move(key: string, by: number): void;
  /** Back to the order of latest activity. */
  reset(): void;
  /** What a screen reader hears after a move. */
  announcement: string;
}

export function useProjectOrder(
  account: InstanceId,
  tree: SidebarTree,
  nameOf: (project: ProjectGroup) => string,
): ProjectOrder {
  const { t } = useTranslation();
  const client = useDaemon();
  const queryClient = useQueryClient();
  const [pending, setPending] = useState<string[] | null>(null);
  const [announcement, setAnnouncement] = useState('');
  const daemonOrder = tree.projects.map((project) => project.key);
  const daemonKey = daemonOrder.join('\n');

  // Once the daemon's order catches up with the one being saved, it is the one shown.
  useEffect(() => {
    if (pending && pending.join('\n') === daemonKey) setPending(null);
  }, [pending, daemonKey]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the key stands for the list
  const order = useMemo(() => pending ?? daemonOrder, [pending, daemonKey]);

  const save = (projects: string[], before: string[] | null) => {
    client
      .call('conversations.arrangeProjects', { instance: account, projects })
      .then(() => queryClient.invalidateQueries({ queryKey: queryKeys.conversationIndex(account) }))
      .catch((error) => {
        setPending(before);
        showToast({
          title: describeError(toApiError(error), currentLanguage()).title,
          tone: 'error',
        });
      });
  };

  const arrange = (next: string[], moved: string) => {
    const before = pending;
    setPending(next);
    const paths = next.map(
      (key) => tree.projects.find((project) => project.key === key)?.path ?? key,
    );
    const project = tree.projects.find((candidate) => candidate.key === moved);
    if (project) {
      setAnnouncement(
        t('sidebar.project.moved', {
          name: nameOf(project),
          place: next.indexOf(moved) + 1,
          count: next.length,
        }),
      );
    }
    save(paths, before);
  };

  return {
    order,
    arranged: (projects) => {
      if (!pending) return [...projects];
      const rank = new Map(pending.map((key, at) => [key, at]));
      return [...projects].sort((a, b) => (rank.get(a.key) ?? -1) - (rank.get(b.key) ?? -1));
    },
    arrange,
    move: (key, by) => {
      const from = order.indexOf(key);
      const to = from + by;
      if (from < 0 || to < 0 || to >= order.length) return;
      arrange(movedOrder(order, key, by > 0 ? to + 1 : to), key);
    },
    reset: () => {
      setPending(null);
      setAnnouncement(t('sidebar.project.reset'));
      save([], pending);
    },
    announcement,
  };
}
