// The marks of an open find, drawn over the transcript's own text with the CSS Custom Highlight
// API, and the jump to the active one. Where the API is missing, or the drawn text does not hold
// the match (Markdown takes its marks out, a fold may still hide it), the row flashes instead.
import { type RefObject, useEffect, useLayoutEffect, useRef } from 'react';
import { stopGlide } from '../transcript/followGlide';
import type { ChatFind } from './findStore';

export const MARK = 'cm-find';
export const ACTIVE_MARK = 'cm-find-active';
export const FLASH_MS = 1400;
const REPAINT_MS = 150;
const MAX_RANGES = 2000;
const SKIPPED = new Set(['SCRIPT', 'STYLE', 'svg']);

interface HighlightLike {
  priority: number;
}
type HighlightConstructor = new (...ranges: Range[]) => HighlightLike;
interface HighlightRegistryLike {
  set(name: string, highlight: HighlightLike): unknown;
  delete(name: string): boolean;
}

function highlightApi(): { registry: HighlightRegistryLike; create: HighlightConstructor } | null {
  const registry =
    typeof CSS === 'undefined'
      ? undefined
      : (CSS as unknown as { highlights?: HighlightRegistryLike }).highlights;
  const create = (globalThis as unknown as { Highlight?: HighlightConstructor }).Highlight;
  return registry && create ? { registry, create } : null;
}

export function canHighlight(): boolean {
  return highlightApi() !== null;
}

function idsOf(element: Element): readonly string[] {
  return (element.getAttribute('data-item-id') ?? '').split(' ').filter(Boolean);
}

/** The element that draws an item: the innermost one named after it. */
export function itemElement(root: ParentNode, itemId: string): HTMLElement | null {
  const quoted = itemId.replace(/["\\]/g, '\\$&');
  const found = root.querySelectorAll<HTMLElement>(`[data-item-id~="${quoted}"]`);
  return found[found.length - 1] ?? null;
}

/**
 * Where `query` appears in the text an item draws, case ignored, left to right, never
 * overlapping; across the element boundaries of highlighted code and coloured output too. The
 * parts of other items drawn inside it are left out.
 */
export function textRanges(
  element: Element,
  itemId: string,
  query: string,
  limit = MAX_RANGES,
): Range[] {
  const needle = query.toLowerCase();
  if (needle.trim() === '' || limit <= 0) return [];
  const nodes: Text[] = [];
  const starts: number[] = [];
  let text = '';
  const walker = document.createTreeWalker(
    element,
    NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT,
    {
      acceptNode(node) {
        if (node.nodeType === Node.TEXT_NODE) return NodeFilter.FILTER_ACCEPT;
        const child = node as Element;
        // What a line repeats of the text under it is no match of its own.
        if (SKIPPED.has(child.tagName) || child.hasAttribute('data-find-skip')) {
          return NodeFilter.FILTER_REJECT;
        }
        const isOther = child.hasAttribute('data-item-id') && !idsOf(child).includes(itemId);
        return isOther ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_SKIP;
      },
    },
  );
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const value = (node as Text).data;
    const lower = value.toLowerCase();
    nodes.push(node as Text);
    starts.push(text.length);
    // Lowering may change a few letters' length; such a text is matched as written.
    text += lower.length === value.length ? lower : value;
  }
  const nodeAt = (offset: number, isEnd: boolean): number => {
    let low = 0;
    let high = nodes.length - 1;
    while (low < high) {
      const middle = Math.ceil((low + high) / 2);
      const start = starts[middle] ?? 0;
      if (isEnd ? start < offset : start <= offset) low = middle;
      else high = middle - 1;
    }
    return low;
  };
  const ranges: Range[] = [];
  for (let at = text.indexOf(needle); at >= 0 && ranges.length < limit; ) {
    const end = at + needle.length;
    const first = nodeAt(at, false);
    const last = nodeAt(end, true);
    const startNode = nodes[first];
    const endNode = nodes[last];
    if (startNode && endNode) {
      const range = document.createRange();
      range.setStart(startNode, at - (starts[first] ?? 0));
      range.setEnd(endNode, end - (starts[last] ?? 0));
      ranges.push(range);
    }
    at = text.indexOf(needle, end);
  }
  return ranges;
}

function scrollsAlong(element: Element, axis: 'x' | 'y'): boolean {
  if (!(element instanceof HTMLElement)) return false;
  const overflow = getComputedStyle(element)[axis === 'y' ? 'overflowY' : 'overflowX'];
  const isOpen = overflow === 'auto' || overflow === 'scroll';
  return axis === 'y'
    ? isOpen && element.scrollHeight > element.clientHeight
    : isOpen && element.scrollWidth > element.clientWidth;
}

function rectOf(target: Range | Element): DOMRect | null {
  return typeof target.getBoundingClientRect === 'function' ? target.getBoundingClientRect() : null;
}

/**
 * Brings `target` to the middle of `scroller`, and of every box that scrolls between them (a
 * command's output, a diff), without moving anything outside the conversation.
 */
export function scrollToMiddle(target: Range | Element, scroller: HTMLElement): void {
  // Measured where the rows are, not where a glide following the end still draws them.
  stopGlide(scroller.firstElementChild);
  // A range's own element may be what scrolls (thinking's text sits right in its box).
  const start =
    target instanceof Element
      ? target.parentElement
      : target.startContainer instanceof Element
        ? target.startContainer
        : target.startContainer.parentElement;
  for (let box = start; box && box !== scroller; box = box.parentElement) {
    if (!scroller.contains(box)) return;
    const rect = rectOf(target);
    if (!rect) break;
    const frame = box.getBoundingClientRect();
    if (scrollsAlong(box, 'y')) {
      box.scrollTop += rect.top + rect.height / 2 - (frame.top + box.clientHeight / 2);
    }
    if (scrollsAlong(box, 'x')) {
      box.scrollLeft += rect.left + rect.width / 2 - (frame.left + box.clientWidth / 2);
    }
  }
  const rect = rectOf(target) ?? (start && start !== scroller ? rectOf(start) : null);
  if (!rect) return;
  const frame = scroller.getBoundingClientRect();
  scroller.scrollTop += rect.top + rect.height / 2 - (frame.top + scroller.clientHeight / 2);
}

const flashing = new WeakMap<Element, number>();

/** The row says "here" once, for when the words themselves cannot be marked. */
export function flashRow(element: HTMLElement): void {
  const running = flashing.get(element);
  if (running !== undefined) {
    window.clearTimeout(running);
    element.removeAttribute('data-find-flash');
    // Read layout so the animation starts over instead of carrying on.
    void element.offsetWidth;
  }
  element.setAttribute('data-find-flash', '');
  flashing.set(
    element,
    window.setTimeout(() => {
      element.removeAttribute('data-find-flash');
      flashing.delete(element);
    }, FLASH_MS),
  );
}

function clearMarks(): void {
  const api = highlightApi();
  api?.registry.delete(MARK);
  api?.registry.delete(ACTIVE_MARK);
}

/**
 * Tints every match the transcript draws and marks the active one; on a jump, brings it to the
 * middle (the folds around it have opened in the same commit) or flashes its row. `root` holds
 * the rows, `scroller` is what scrolls them.
 */
export function useFindHighlights(
  find: ChatFind | null,
  root: RefObject<HTMLElement | null>,
  scroller: RefObject<HTMLElement | null>,
): void {
  const isPainted = useRef(false);
  const jumped = useRef(0);
  const latest = useRef(find);
  latest.current = find;
  const isOpen = find !== null;

  const paint = useRef((isJump: boolean) => {
    const current = latest.current;
    const element = root.current;
    if (!current || !element) return;
    const query = current.foundQuery ?? '';
    const active = current.matches[current.active] ?? null;
    const ranges: Range[] = [];
    let activeRange: Range | null = null;
    for (const itemId of new Set(current.matches.map((match) => match.itemId))) {
      const owner = itemElement(element, itemId);
      if (!owner) continue;
      const found = textRanges(owner, itemId, query, MAX_RANGES - ranges.length);
      if (active?.itemId === itemId) activeRange = found[active.index] ?? null;
      ranges.push(...found);
    }
    const api = highlightApi();
    if (api) {
      api.registry.set(MARK, new api.create(...ranges.filter((range) => range !== activeRange)));
      const mark = new api.create(...(activeRange ? [activeRange] : []));
      mark.priority = 1;
      api.registry.set(ACTIVE_MARK, mark);
      isPainted.current = true;
    }
    const box = scroller.current;
    if (!isJump || !active || !box) return;
    const owner = itemElement(element, active.itemId);
    if (activeRange) scrollToMiddle(activeRange, box);
    else if (owner) scrollToMiddle(owner, box);
    if (owner && (!api || !activeRange)) flashRow(owner);
  });

  const serial = find?.revealed?.serial ?? 0;
  // biome-ignore lint/correctness/useExhaustiveDependencies: what was found, and each jump, are what call for painting.
  useLayoutEffect(() => {
    if (!find) return;
    const isJump = serial !== 0 && serial !== jumped.current;
    jumped.current = serial;
    paint.current(isJump);
  }, [find?.foundQuery, find?.matches, find?.active, serial]);

  // What opens and what streams in after the jump gets its marks too.
  useEffect(() => {
    const element = root.current;
    if (!isOpen || !element || typeof MutationObserver === 'undefined') return;
    let timer: number | null = null;
    const observer = new MutationObserver(() => {
      if (timer !== null) return;
      timer = window.setTimeout(() => {
        timer = null;
        paint.current(false);
      }, REPAINT_MS);
    });
    observer.observe(element, { childList: true, subtree: true, characterData: true });
    return () => {
      observer.disconnect();
      if (timer !== null) window.clearTimeout(timer);
    };
  }, [isOpen, root]);

  useEffect(() => {
    if (isOpen || !isPainted.current) return;
    isPainted.current = false;
    clearMarks();
  }, [isOpen]);

  useEffect(
    () => () => {
      if (isPainted.current) clearMarks();
    },
    [],
  );
}
