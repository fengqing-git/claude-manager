// Where the keyboard goes in the sidebar: to the row on screen when the list floats over a
// narrow card, to a project brought into view from elsewhere, and what the list's own keys do
// before the tree handles the rest.
import { type KeyboardEvent, type RefObject, useEffect } from 'react';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { isMac } from '@/lib/platform';
import type { MenuPoint } from './RowParts';
import type { MenuRequest } from './SidebarMenu';
import { rowPageAway, sidebarRow } from './sidebarDom';
import { clearReveal, useSidebarStore } from './sidebarStore';
import {
  type ConversationNode,
  isTaskRow,
  projectRowKey,
  type ShellNode,
  type SidebarTree,
} from './sidebarTree';

/** How long a request to show a project waits for the list to come up. */
const REVEAL_FOR_MS = 3000;

function besideRow(row: HTMLElement): MenuPoint {
  const box = row.getBoundingClientRect();
  return { x: box.left + 24, y: box.bottom };
}

function isTyping(target: EventTarget | null): boolean {
  return target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement;
}

/** Opened over the conversation, the keyboard goes to the row on screen, once it is laid out. */
export function useOverlayFocus(list: RefObject<HTMLElement | null>, isOverlay: boolean): void {
  useEffect(() => {
    const container = list.current;
    if (!isOverlay || !container) return;
    const find = () => container.querySelector<HTMLElement>('[role="row"][data-current]');
    const row = find();
    if (row) {
      row.focus();
      return;
    }
    container.focus();
    const observer = new MutationObserver(() => {
      const found = find();
      if (!found) return;
      observer.disconnect();
      if (document.activeElement === container) found.focus();
    });
    observer.observe(container, { childList: true, subtree: true });
    return () => observer.disconnect();
  }, [list, isOverlay]);
}

/** A project another part of the app asked to show, such as the start screen's 「查看全部」. */
export function useReveal(list: RefObject<HTMLElement | null>, account: string): void {
  const reveal = useSidebarStore((state) => state.reveal);
  useEffect(() => {
    if (reveal?.account !== account) return;
    // One the list could not show at the time is not shown later, out of the blue.
    if (Date.now() - reveal.at > REVEAL_FOR_MS) {
      clearReveal();
      return;
    }
    const timer = window.setTimeout(() => {
      const row = sidebarRow(list.current, projectRowKey(reveal.project));
      clearReveal();
      if (!row) return;
      const isCalm = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
      row.scrollIntoView({ block: 'start', behavior: isCalm ? 'auto' : 'smooth' });
      row.focus({ preventScroll: true });
    }, 0);
    return () => window.clearTimeout(timer);
  }, [list, reveal, account]);
}

export interface SidebarKeys {
  tree: SidebarTree;
  search: RefObject<HTMLInputElement | null>;
  /** What the rows scroll in. */
  scroller: RefObject<HTMLElement | null>;
  isSearching: boolean;
  isOverlay: boolean;
  onMenu(request: MenuRequest): void;
  onRowMenu(node: ConversationNode | ShellNode, point: MenuPoint): void;
  /** Opens the row, as a click on it would. */
  onPick(key: string): void;
  moveProject(key: string, by: number): void;
  close(): void;
}

/**
 * The list's own keys, before the tree's: ⌘F to the search, the menu key and Shift+F10 for a
 * row's menu, Return to open a conversation (the tree itself takes only Space once one is on
 * screen), Page Up and Page Down (the tree, which does not scroll itself, would go to its end),
 * ⌥↑ ⌥↓ to move a project, and Escape to put a floating list away, from an empty search too.
 */
export function sidebarKeyHandler(keys: SidebarKeys) {
  return (event: KeyboardEvent<HTMLElement>) => {
    const isFind = event.key.toLowerCase() === 'f' && (isMac() ? event.metaKey : event.ctrlKey);
    if (isFind && !event.shiftKey && !event.altKey) {
      event.preventDefault();
      event.stopPropagation();
      keys.search.current?.focus();
      keys.search.current?.select();
      return;
    }
    const isSpentSearch = event.target === keys.search.current && !keys.search.current?.value;
    const leavesSearch = isSpentSearch && event.key === 'Escape' && !isComposing(event);
    if (isTyping(event.target) && !leavesSearch) return;
    const row =
      event.target instanceof Element ? event.target.closest<HTMLElement>('[data-key]') : null;
    const key = row?.dataset.key ?? null;
    const isMenuKey = event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10');
    if (isMenuKey && row && key) {
      event.preventDefault();
      event.stopPropagation();
      const point = besideRow(row);
      const projectKey = row.dataset.project;
      const project = projectKey
        ? keys.tree.projects.find((candidate) => candidate.key === projectKey)
        : null;
      if (project) keys.onMenu({ kind: 'project', project, ...point });
      const node = keys.tree.byKey.get(key);
      if (node && !isTaskRow(node)) keys.onRowMenu(node, point);
      return;
    }
    const hasModifier = event.altKey || event.ctrlKey || event.metaKey || event.shiftKey;
    const isOnRow = event.target === row && key !== null && keys.tree.byKey.has(key);
    if (event.key === 'Enter' && !hasModifier && isOnRow) {
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) keys.onPick(key);
      return;
    }
    const isPage = event.key === 'PageDown' || event.key === 'PageUp';
    if (isPage && !hasModifier && row && keys.scroller.current) {
      event.preventDefault();
      event.stopPropagation();
      const direction = event.key === 'PageDown' ? 'down' : 'up';
      rowPageAway(row, keys.scroller.current, direction).focus();
      return;
    }
    const isMove = event.altKey && (event.key === 'ArrowUp' || event.key === 'ArrowDown');
    if (isMove && row?.dataset.project !== undefined && !keys.isSearching) {
      event.preventDefault();
      event.stopPropagation();
      keys.moveProject(row.dataset.project, event.key === 'ArrowUp' ? -1 : 1);
      return;
    }
    if (keys.isOverlay && event.key === 'Escape') {
      event.stopPropagation();
      keys.close();
    }
  };
}
