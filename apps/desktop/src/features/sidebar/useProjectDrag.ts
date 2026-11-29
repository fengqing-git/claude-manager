// Moving a project up or down the sidebar by dragging its row: the row lifts off under the
// pointer, a line shows where it will land, the list scrolls near its edges, and on release the
// rows glide to their new places. Pointer events, not HTML drag and drop, which the shell's
// file drops take over on Windows. Escape puts it back.
import {
  type PointerEvent,
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';

/** How far the pointer moves before a press becomes a drag. */
const SLOP_PX = 4;
const EDGE_PX = 32;
const SCROLL_STEP_PX = 10;
const GLIDE_MS = 220;
/** A press that ended a drag is not also a click on the row. */
const CLICK_GUARD_MS = 300;

interface Block {
  key: string;
  rows: HTMLElement[];
  top: number;
  bottom: number;
}

interface Session {
  key: string;
  pointer: number;
  startX: number;
  startY: number;
  row: HTMLElement;
  /** Where in the row the pointer took hold. */
  grab: number;
  blocks: Block[];
  ghost: HTMLElement | null;
  line: HTMLElement | null;
  target: number;
  lastY: number;
  scroll: number | null;
}

export interface ProjectDrag {
  /** The project being dragged. */
  dragging: string | null;
  onPointerDown(key: string, event: PointerEvent<HTMLElement>): void;
  /** Whether a press on the project's row just ended a drag, and so is no click. */
  justDragged(key: string): boolean;
}

function prefersLessMotion(): boolean {
  return window.matchMedia?.('(prefers-reduced-motion: reduce)').matches === true;
}

/** Each project's rows in the list, its own row first, with where they start and end. */
function blocksIn(list: HTMLElement, scroller: HTMLElement): Block[] {
  const origin = scroller.getBoundingClientRect().top - scroller.scrollTop;
  const rows = [...list.querySelectorAll<HTMLElement>('[role="row"][data-key]')];
  const blocks: Block[] = [];
  for (const row of rows) {
    const project = row.dataset.project;
    if (project !== undefined) {
      blocks.push({ key: project, rows: [row], top: 0, bottom: 0 });
      continue;
    }
    const last = blocks.at(-1);
    // Rows before the first project (the pinned ones) belong to no block.
    if (last && row.closest('[data-section="projects"]')) last.rows.push(row);
  }
  for (const block of blocks) {
    const first = block.rows[0]?.getBoundingClientRect();
    const end = block.rows.at(-1)?.getBoundingClientRect();
    block.top = (first?.top ?? 0) - origin;
    block.bottom = (end?.bottom ?? 0) - origin;
  }
  return blocks;
}

/** Where between the blocks a point lands: 0 before the first, `blocks.length` after the last. */
function gapAt(blocks: readonly Block[], y: number): number {
  let best = 0;
  let distance = Number.POSITIVE_INFINITY;
  for (let index = 0; index <= blocks.length; index += 1) {
    const gap = index === 0 ? blocks[0]?.top : blocks[index - 1]?.bottom;
    if (gap === undefined) continue;
    const away = Math.abs(gap - y);
    if (away < distance) {
      distance = away;
      best = index;
    }
  }
  return best;
}

function gapY(blocks: readonly Block[], index: number): number {
  const before = blocks[index - 1];
  const after = blocks[index];
  if (before && after) return (before.bottom + after.top) / 2;
  return before ? before.bottom : (after?.top ?? 0);
}

/** The order after moving `key` to the gap `target`. */
export function movedOrder(order: readonly string[], key: string, target: number): string[] {
  const from = order.indexOf(key);
  if (from < 0) return [...order];
  const rest = order.filter((other) => other !== key);
  const at = target > from ? target - 1 : target;
  return [...rest.slice(0, at), key, ...rest.slice(at)];
}

export function useProjectDrag({
  list,
  scroller,
  order,
  onMove,
  classes,
}: {
  list: RefObject<HTMLElement | null>;
  scroller: RefObject<HTMLElement | null>;
  order: readonly string[];
  onMove(order: string[], moved: string): void;
  /** How the lifted row and the landing line look. */
  classes: { ghost: string; line: string };
}): ProjectDrag {
  const [dragging, setDragging] = useState<string | null>(null);
  const session = useRef<Session | null>(null);
  const ended = useRef<{ key: string; at: number } | null>(null);
  const before = useRef<Map<string, number> | null>(null);
  /** Ends the drag under way without moving anything. */
  const abandon = useRef<(() => void) | null>(null);
  const latest = useRef({ order, onMove, classes });
  latest.current = { order, onMove, classes };

  // After a move the rows glide from where they were.
  const orderKey = order.join('\n');
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs once the new order is laid out
  useLayoutEffect(() => {
    const positions = before.current;
    before.current = null;
    const container = list.current;
    if (!positions || !container || prefersLessMotion()) return;
    for (const row of container.querySelectorAll<HTMLElement>('[role="row"][data-key]')) {
      const was = positions.get(row.dataset.key ?? '');
      if (was === undefined) continue;
      const shift = was - row.getBoundingClientRect().top;
      if (Math.abs(shift) < 1) continue;
      row.animate([{ transform: `translateY(${shift}px)` }, { transform: 'none' }], {
        duration: GLIDE_MS,
        easing: 'cubic-bezier(0.2, 0.8, 0.2, 1)',
      });
    }
  }, [orderKey, list]);

  const finish = useCallback(
    (drop: boolean) => {
      const current = session.current;
      session.current = null;
      if (!current) return;
      if (current.scroll !== null) window.clearInterval(current.scroll);
      current.ghost?.remove();
      current.line?.remove();
      for (const block of current.blocks) {
        for (const row of block.rows) delete row.dataset.lifted;
      }
      document.documentElement.style.removeProperty('cursor');
      document.body.style.removeProperty('user-select');
      if (current.ghost === null) return;
      ended.current = { key: current.key, at: Date.now() };
      setDragging(null);
      if (!drop) return;
      const { order: now, onMove: move } = latest.current;
      const next = movedOrder(now, current.key, current.target);
      if (next.join('\n') === now.join('\n')) return;
      const container = list.current;
      if (container) {
        before.current = new Map(
          [...container.querySelectorAll<HTMLElement>('[role="row"][data-key]')].map((row) => [
            row.dataset.key ?? '',
            row.getBoundingClientRect().top,
          ]),
        );
      }
      move(next, current.key);
    },
    [list],
  );

  const place = useCallback(
    (current: Session, clientY: number) => {
      const container = scroller.current;
      if (!container || !current.ghost) return;
      const box = container.getBoundingClientRect();
      const y = clientY - box.top + container.scrollTop;
      current.target = gapAt(current.blocks, y);
      const top = Math.min(Math.max(clientY - current.grab, box.top - 8), box.bottom - 22);
      current.ghost.style.transform = `translate3d(0, ${top}px, 0) scale(1.02)`;
      if (current.line) {
        current.line.style.transform = `translateY(${gapY(current.blocks, current.target) - 1}px)`;
      }
    },
    [scroller],
  );

  const lift = useCallback(
    (current: Session) => {
      const container = scroller.current;
      const host = list.current;
      if (!container || !host) return;
      current.blocks = blocksIn(host, container);
      const box = current.row.getBoundingClientRect();
      const ghost = current.row.cloneNode(true) as HTMLElement;
      ghost.removeAttribute('id');
      ghost.setAttribute('aria-hidden', 'true');
      ghost.classList.add(latest.current.classes.ghost);
      // Narrower than the row and a little in, so the line it lands on shows beside it.
      Object.assign(ghost.style, {
        position: 'fixed',
        top: '0',
        left: `${box.left + 14}px`,
        width: 'auto',
        maxWidth: `${box.width - 28}px`,
        margin: '0',
        paddingRight: '14px',
        zIndex: '1000',
        pointerEvents: 'none',
      });
      // Inside the panel, so it keeps the card's light or dark scheme.
      (host.closest('nav') ?? document.body).append(ghost);
      const line = document.createElement('div');
      line.className = latest.current.classes.line;
      line.setAttribute('aria-hidden', 'true');
      container.append(line);
      current.ghost = ghost;
      current.line = line;
      // The project's rows stay where they are, faded, until it lands.
      for (const row of current.blocks.find((block) => block.key === current.key)?.rows ?? []) {
        row.dataset.lifted = '';
      }
      document.documentElement.style.cursor = 'grabbing';
      document.body.style.userSelect = 'none';
      current.scroll = window.setInterval(() => {
        const edges = container.getBoundingClientRect();
        const step =
          current.lastY < edges.top + EDGE_PX
            ? -SCROLL_STEP_PX
            : current.lastY > edges.bottom - EDGE_PX
              ? SCROLL_STEP_PX
              : 0;
        if (step === 0) return;
        container.scrollTop += step;
        place(current, current.lastY);
      }, 16);
      setDragging(current.key);
      place(current, current.lastY);
    },
    [list, scroller, place],
  );

  const onPointerDown = useCallback(
    (key: string, event: PointerEvent<HTMLElement>) => {
      if (event.button !== 0 || event.ctrlKey || event.metaKey || session.current) return;
      if (latest.current.order.length < 2) return;
      const row = event.currentTarget;
      const box = row.getBoundingClientRect();
      const current: Session = {
        key,
        pointer: event.pointerId,
        startX: event.clientX,
        startY: event.clientY,
        row,
        grab: event.clientY - box.top,
        blocks: [],
        ghost: null,
        line: null,
        target: 0,
        lastY: event.clientY,
        scroll: null,
      };
      session.current = current;
      const move = (moved: globalThis.PointerEvent) => {
        if (moved.pointerId !== current.pointer || session.current !== current) return;
        current.lastY = moved.clientY;
        if (!current.ghost) {
          const far = Math.hypot(moved.clientX - current.startX, moved.clientY - current.startY);
          if (far < SLOP_PX) return;
          lift(current);
          return;
        }
        moved.preventDefault();
        place(current, moved.clientY);
      };
      const stop = (drop: boolean) => {
        window.removeEventListener('pointermove', move);
        window.removeEventListener('pointerup', up);
        window.removeEventListener('pointercancel', cancel);
        window.removeEventListener('keydown', onEscape, true);
        window.removeEventListener('blur', cancel);
        if (abandon.current === cancel) abandon.current = null;
        finish(drop);
      };
      const up = (released: globalThis.PointerEvent) => {
        if (released.pointerId === current.pointer) stop(true);
      };
      const cancel = () => stop(false);
      const onEscape = (pressed: KeyboardEvent) => {
        if (pressed.key !== 'Escape' || !current.ghost) return;
        pressed.preventDefault();
        pressed.stopPropagation();
        stop(false);
      };
      window.addEventListener('pointermove', move);
      window.addEventListener('pointerup', up);
      window.addEventListener('pointercancel', cancel);
      window.addEventListener('keydown', onEscape, true);
      // Leaving the window, or the list going away, puts the project back where it was.
      window.addEventListener('blur', cancel);
      abandon.current = cancel;
    },
    [finish, lift, place],
  );

  useEffect(() => () => abandon.current?.(), []);

  return {
    dragging,
    onPointerDown,
    justDragged: (key) => {
      const last = ended.current;
      return last !== null && last.key === key && Date.now() - last.at < CLICK_GUARD_MS;
    },
  };
}
