// The order of the account's projects as the person arranges it: shown at once, saved with the
// daemon, put back if the daemon refuses, and told to screen readers.
import { useQueryClient } from '@tanstack/react-query';
import { useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { create } from 'zustand';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useConversationIndex } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceId } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import { projectKey } from './projectPaths';
import type { ProjectGroup, SidebarTree } from './sidebarTree';
import { movedOrder } from './useProjectDrag';

/** The daemon keeps no longer order than this. */
const MAX_ARRANGED = 500;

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

/** An order the person gave the account's projects. */
interface GivenOrder {
  /** `projectKey`s, first to last. */
  keys: readonly string[];
  /** All of it shows until a list read from this moment on is in. */
  heldUntil: number;
}

/**
 * The last one given in each account, while the app runs. The daemon's list leaves out the folders
 * only open tabs know of: this is what they go by.
 */
const useGivenOrders = create<Record<InstanceId, GivenOrder>>()(() => ({}));

const givenOrder = (account: InstanceId) => useGivenOrders.getState()[account];

function giveOrder(account: InstanceId, order: GivenOrder | undefined): void {
  const { [account]: _was, ...others } = useGivenOrders.getState();
  useGivenOrders.setState(order ? { ...others, [account]: order } : others, true);
}

/** For tests: as when the app opens. */
export function forgetGivenOrders(): void {
  useGivenOrders.setState({}, true);
}

/** `order` with what it lacks of `guide`: after the one before it there, else before the next. */
function filledIn(order: readonly string[], guide: readonly string[]): string[] {
  const filled = [...order];
  guide.forEach((key, at) => {
    if (filled.includes(key)) return;
    const before = guide[at - 1];
    const next = guide.slice(at + 1).find((other) => filled.includes(other));
    if (before !== undefined) filled.splice(filled.indexOf(before) + 1, 0, key);
    else if (next !== undefined) filled.splice(filled.indexOf(next), 0, key);
    else filled.push(key);
  });
  return filled;
}

/**
 * The order on screen. Once it is no longer held, the one given only places the folders open tabs
 * alone know of, among the rest as the daemon has them. Folders new since come first either way.
 */
function orderOnScreen(
  projects: readonly ProjectGroup[],
  given: GivenOrder | undefined,
  isHeld: boolean,
): string[] {
  const listed = projects.map((project) => project.key);
  const guide = (given?.keys ?? []).filter((key) => listed.includes(key));
  const others = projects
    .filter(({ key, updatedAt }) => !guide.includes(key) || (!isHeld && updatedAt > 0))
    .map(({ key }) => key);
  return filledIn(others, guide);
}

export function useProjectOrder(
  account: InstanceId,
  tree: SidebarTree,
  nameOf: (project: ProjectGroup) => string,
): ProjectOrder {
  const { t } = useTranslation();
  const client = useDaemon();
  const queryClient = useQueryClient();
  const { data: index, dataUpdatedAt: readAt } = useConversationIndex(account);
  const given = useGivenOrders((state) => state[account]);
  const [announcement, setAnnouncement] = useState('');
  const isHeld = given !== undefined && readAt < given.heldUntil;

  const order = useMemo(
    () => orderOnScreen(tree.projects, given, isHeld),
    [tree.projects, given, isHeld],
  );

  const save = (keys: readonly string[] | undefined, projects: string[]) => {
    const before = givenOrder(account);
    const hold = (heldUntil: number) => giveOrder(account, keys && { keys, heldUntil });
    // One given since stands: the answer to its own save settles it.
    const isLatest = () => givenOrder(account)?.keys === keys;
    hold(Number.POSITIVE_INFINITY);
    client
      .call('conversations.arrangeProjects', { instance: account, projects })
      .then(() => {
        if (isLatest()) hold(Date.now());
        return queryClient.invalidateQueries({ queryKey: queryKeys.conversationIndex(account) });
      })
      .catch((error) => {
        if (isLatest()) giveOrder(account, before && { ...before, heldUntil: 0 });
        showToast({
          title: describeError(toApiError(error), currentLanguage()).title,
          tone: 'error',
        });
      });
  };

  /**
   * The paths to save for `next`: with the folders that have no row now, all in them pinned or
   * hidden, where they were among the ones not `moved`. Left out, they would come back on top.
   */
  const pathsOf = (next: readonly string[], moved: string): string[] => {
    const known = (index?.projects ?? []).map(({ path }) => ({ key: projectKey(path), path }));
    const paths = new Map([...known, ...tree.projects].map(({ key, path }) => [key, path]));
    const others = known.map(({ key }) => key).filter((key) => key !== moved);
    const all = filledIn(next, others);
    return (all.length > MAX_ARRANGED ? next : all).map((key) => paths.get(key) ?? key);
  };

  const arrange = (next: string[], moved: string) => {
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
    save(next, pathsOf(next, moved));
  };

  return {
    order,
    arranged: (projects) => {
      const rank = new Map(order.map((key, at) => [key, at]));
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
      setAnnouncement(t('sidebar.project.reset'));
      save(undefined, []);
    },
    announcement,
  };
}
