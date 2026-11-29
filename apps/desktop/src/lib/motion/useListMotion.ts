import { useEffect, useId, useLayoutEffect, useReducer, useRef } from 'react';
import {
  cancelMotion,
  type FoldStart,
  fold,
  foldedFrames,
  MOTION_ID,
  measureFold,
  unfold,
} from './heights';
import { canAnimate, motionDuration, motionEasing, motionScale } from './tokens';

export interface ListMotionEntry<T> {
  item: T;
  key: string;
  /** On its way out: it fades, then folds away. Render it as usual; it is made inert. */
  isExiting: boolean;
}

export interface ListMotionRowProps {
  'data-motion-key': string;
  'data-exiting'?: true;
  inert?: boolean;
}

export interface ListMotion<T> {
  /** The items in order, with the ones just removed still in place while they leave. */
  entries: readonly ListMotionEntry<T>[];
  /** Spread on the list's own element (a `ListGroup`, a `ul`). */
  listProps: { 'data-motion-list': string };
  /** Spread on each row's outermost element. */
  rowProps(entry: ListMotionEntry<T>): ListMotionRowProps;
}

interface Box {
  top: number;
  left: number;
}

interface Committed<T> {
  entries: readonly ListMotionEntry<T>[];
  signature: string;
}

function canKeepLeavers(): boolean {
  return typeof Element !== 'undefined' && typeof Element.prototype.animate === 'function';
}

/** The new items in their order, with leaving ones kept after the neighbour they had. */
function merge<T>(
  previous: readonly ListMotionEntry<T>[],
  items: readonly T[],
  keyOf: (item: T) => string,
  gone: ReadonlySet<string>,
): ListMotionEntry<T>[] {
  const entries = items.map((item) => ({ item, key: keyOf(item), isExiting: false }));
  if (!canKeepLeavers()) return entries;
  const present = new Set(entries.map((entry) => entry.key));
  let anchor: string | null = null;
  for (const entry of previous) {
    if (present.has(entry.key)) {
      anchor = entry.key;
      continue;
    }
    if (gone.has(entry.key)) continue;
    const at = anchor === null ? 0 : entries.findIndex((other) => other.key === anchor) + 1;
    entries.splice(at, 0, { ...entry, isExiting: true });
    anchor = entry.key;
  }
  return entries;
}

function rowsOf(listId: string): Map<string, HTMLElement> {
  const rows = new Map<string, HTMLElement>();
  if (typeof document === 'undefined') return rows;
  const list = document.querySelector(`[data-motion-list="${listId}"]`);
  if (!list) return rows;
  for (const row of list.querySelectorAll<HTMLElement>('[data-motion-key]')) {
    const key = row.dataset.motionKey;
    if (key !== undefined && row.closest('[data-motion-list]') === list) rows.set(key, row);
  }
  return rows;
}

function boxesOf(listId: string): Map<string, Box> {
  const boxes = new Map<string, Box>();
  for (const [key, row] of rowsOf(listId)) {
    const { top, left } = row.getBoundingClientRect();
    boxes.set(key, { top, left });
  }
  return boxes;
}

/** Each gliding row's own glide, and the stacking it had before, put back when that glide ends. */
const glides = new WeakMap<
  HTMLElement,
  { animation: Animation; position: string; zIndex: string }
>();

/**
 * Slides a row from where it was to where it is now, above the rows it crosses: it stacks on
 * top only while it glides.
 */
function glide(row: HTMLElement, from: Box, now: Box): void {
  const dx = from.left - now.left;
  const dy = from.top - now.top;
  if (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5) return;
  const duration = motionDuration('panel');
  const resting = glides.get(row) ?? { position: row.style.position, zIndex: row.style.zIndex };
  row.style.position = 'relative';
  row.style.zIndex = '1';
  const animation = row.animate(
    [{ transform: `translate(${dx}px, ${dy}px)` }, { transform: 'translate(0px, 0px)' }],
    { duration, easing: motionEasing('ease-out'), id: MOTION_ID },
  );
  glides.set(row, { animation, position: resting.position, zIndex: resting.zIndex });
  // Only this glide's end puts the stacking back; a later glide of the same row keeps it.
  const settle = () => {
    const current = glides.get(row);
    if (current?.animation !== animation) return;
    glides.delete(row);
    row.style.position = current.position;
    row.style.zIndex = current.zIndex;
  };
  animation.onfinish = settle;
  animation.oncancel = settle;
  // A hidden window may hold the timeline still; the row must not stay out of place.
  setTimeout(() => {
    animation.cancel();
    settle();
  }, duration + 40);
}

/**
 * A row joining the list: it opens into place from its measured `frames`, or, while others move
 * or under reduced motion (no `frames`), only fades in.
 */
function arrive(row: HTMLElement, frames: [Keyframe, Keyframe] | null, isReduced: boolean): void {
  if (frames) {
    unfold(row, frames);
    return;
  }
  row.animate([{ opacity: 0 }, { opacity: 1 }], {
    duration: motionDuration(isReduced ? 'fade' : 'short'),
    easing: motionEasing('ease-out'),
    id: MOTION_ID,
  });
}

/**
 * Lets a list's rows arrive, leave and change places smoothly. Removed rows stay a moment,
 * fading and folding away so the rows below close the gap; added ones open into place; rows
 * that change order slide to their new places. The first items shown arrive with the page,
 * without motion of their own. Only rows given `rowProps` move.
 *
 *   const motion = useListMotion(proxies, (proxy) => proxy.id);
 *   <ListGroup {...motion.listProps}>
 *     {motion.entries.map((entry) => <ProxyRow key={entry.key} {...motion.rowProps(entry)} … />)}
 *   </ListGroup>
 *
 * Where nothing can be animated (tests), removed rows go at once, as without this hook.
 */
export function useListMotion<T>(
  items: readonly T[] | undefined,
  keyOf: (item: T) => string,
): ListMotion<T> {
  const listId = useId();
  const [, rerender] = useReducer((count: number) => count + 1, 0);
  const committed = useRef<Committed<T>>({ entries: [], signature: '' });
  const gone = useRef(new Set<string>());
  const leaving = useRef(new Map<string, () => void>());
  const before = useRef<Map<string, Box> | null>(null);
  const isLive = useRef(false);

  const entries = items ? merge(committed.current.entries, items, keyOf, gone.current) : [];
  const signature = entries.map((entry) => entry.key).join('\n');
  // Where the rows stand before this change reaches the page, to slide them from there.
  if (isLive.current && signature !== committed.current.signature) before.current = boxesOf(listId);

  useLayoutEffect(() => {
    const previous = committed.current;
    committed.current = { entries, signature };
    for (const key of gone.current) {
      if (!entries.some((entry) => entry.key === key)) gone.current.delete(key);
    }
    if (!items) return;
    if (!isLive.current) {
      isLive.current = true;
      return;
    }
    const rows = rowsOf(listId);
    const scale = motionScale();
    // What moves rows is written first, then everything is read, then every animation starts,
    // so the page is laid out once for the whole list rather than once per row.
    const exits: { key: string; row: HTMLElement | undefined; start?: FoldStart }[] = [];
    for (const entry of entries) {
      const row = rows.get(entry.key);
      const stop = leaving.current.get(entry.key);
      if (entry.isExiting && !stop) {
        exits.push({ key: entry.key, row });
      } else if (!entry.isExiting && stop) {
        // Added again before it was gone.
        stop();
        leaving.current.delete(entry.key);
        if (row) {
          cancelMotion(row);
          row.style.overflow = '';
        }
      }
    }
    const from = before.current;
    before.current = null;
    const gliding: { row: HTMLElement; from: Box; to?: Box }[] = [];
    const arriving: { row: HTMLElement; frames?: [Keyframe, Keyframe] | null }[] = [];
    let isReordered = false;
    if (previous.signature !== signature) {
      const was = new Set(previous.entries.map((entry) => entry.key));
      const now = new Set(entries.map((entry) => entry.key));
      const stayed = entries.filter((entry) => was.has(entry.key)).map((entry) => entry.key);
      const stayedBefore = previous.entries
        .filter((entry) => now.has(entry.key))
        .map((entry) => entry.key);
      isReordered = stayed.some((key, index) => key !== stayedBefore[index]);
      for (const entry of entries) {
        const row = rows.get(entry.key);
        const box = from?.get(entry.key);
        if (entry.isExiting || !row || !canAnimate(row)) continue;
        if (!was.has(entry.key)) arriving.push({ row });
        else if (isReordered && scale > 0 && box) gliding.push({ row, from: box });
      }
    }
    for (const { row } of gliding) cancelMotion(row);

    for (const exit of exits) {
      if (exit.row && canAnimate(exit.row)) exit.start = measureFold(exit.row);
    }
    for (const glider of gliding) {
      const { top, left } = glider.row.getBoundingClientRect();
      glider.to = { top, left };
    }
    for (const arrival of arriving) {
      arrival.frames = isReordered || scale === 0 ? null : foldedFrames(arrival.row);
    }

    for (const { key, row, start } of exits) {
      const finish = () => {
        leaving.current.delete(key);
        gone.current.add(key);
        rerender();
      };
      if (row && start) leaving.current.set(key, fold(row, finish, start));
      else setTimeout(finish, 0);
    }
    for (const { row, from: box, to } of gliding) if (to) glide(row, box, to);
    for (const { row, frames } of arriving) arrive(row, frames ?? null, scale === 0);
  });

  useEffect(() => {
    const timers = leaving.current;
    return () => {
      for (const stop of timers.values()) stop();
      timers.clear();
    };
  }, []);

  return {
    entries,
    listProps: { 'data-motion-list': listId },
    rowProps: (entry) =>
      entry.isExiting
        ? { 'data-motion-key': entry.key, 'data-exiting': true, inert: true }
        : { 'data-motion-key': entry.key },
  };
}
