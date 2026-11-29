// Moving a check in its list: by its grip with the pointer — past a few pixels the row lifts and
// follows it, a line shows where it would land, and letting go keeps the new order — or with
// the keyboard — Space lifts it, the arrows (Home, End) move it, Space or Enter puts it down,
// Escape puts it back. Pointer events rather than HTML drag and drop, which the shell's file
// drops take over on Windows (as 陣容's cards do).
import { GripVertical } from 'lucide-react';
import {
  type FocusEvent,
  type KeyboardEvent,
  type PointerEvent,
  type RefObject,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { useTranslation } from 'react-i18next';
import { canAnimate, motionDuration, motionEasing, motionScale } from '@/lib/motion/tokens';
import { announce } from '@/ui/LiveRegion';
import { keyTarget, landingAt } from '../settings/projects/checkListModel';
import styles from './CheckList.module.css';

const SLOP_PX = 4;
const ROW_GAP_PX = 8;
const ROW = '[data-check-row]';
const GRIP = '[data-check-grip]';

export interface Lift {
  from: number;
  to: number;
}

interface Session {
  pointer: number;
  from: number;
  startY: number;
  dy: number;
  row: HTMLElement | null;
  rects: DOMRect[];
  boxTop: number;
  isActive: boolean;
}

export interface PointerDrag {
  from: number;
  to: number;
  /** Where the landing line shows, from the list's top. */
  line: number | null;
}

/** A row let go where it was: it glides back from under the pointer. */
function settleBack(row: HTMLElement | null, dy: number): void {
  if (!row || !canAnimate(row) || motionScale() === 0) return;
  const duration = motionDuration('panel');
  const animation = row.animate([{ transform: `translateY(${dy}px)` }, { transform: 'none' }], {
    duration,
    easing: motionEasing('ease-out'),
  });
  setTimeout(() => animation.cancel(), duration + 40);
}

/**
 * The line between rows where a row dragged from `from` lands at `to`: in the middle of the gap
 * each row keeps under itself (`.rowItem`'s 8 px).
 */
function lineAt(rects: readonly DOMRect[], from: number, to: number, boxTop: number) {
  const target = rects[to];
  if (to === from || !target) return null;
  const edge = to < from ? target.top - ROW_GAP_PX / 2 : target.bottom - ROW_GAP_PX / 2;
  return edge - boxTop;
}

export function useCheckListReorder({
  box,
  count,
  isDisabled,
  nameAt,
  onMove,
}: {
  box: RefObject<HTMLElement | null>;
  count: number;
  isDisabled: boolean;
  /** The words a row is announced by. */
  nameAt: (index: number) => string;
  onMove: (from: number, to: number) => void;
}) {
  const { t } = useTranslation();
  const key = 'teamsSettings.file.checkList';
  const [lift, setLift] = useState<Lift | null>(null);
  const [drag, setShownDrag] = useState<PointerDrag | null>(null);
  const shownDrag = useRef<PointerDrag | null>(null);
  const setDrag = useCallback((next: PointerDrag | null) => {
    shownDrag.current = next;
    setShownDrag(next);
  }, []);
  const session = useRef<Session | null>(null);
  const latest = useRef({ onMove, nameAt });
  latest.current = { onMove, nameAt };
  const hintId = useId();

  const gripAt = useCallback(
    (index: number) =>
      box.current?.querySelectorAll<HTMLElement>(ROW)[index]?.querySelector<HTMLElement>(GRIP),
    [box],
  );

  // A lifted row the list redrew in its new place loses the focus; it comes back to its grip.
  useLayoutEffect(() => {
    if (!lift) return;
    const grip = gripAt(lift.to);
    if (grip && document.activeElement !== grip) grip.focus({ preventScroll: true });
    grip?.scrollIntoView?.({ block: 'nearest' });
  }, [lift, gripAt]);

  /** The grip to focus once the list shows the order a drop left. */
  const refocus = useRef<number | null>(null);
  useLayoutEffect(() => {
    if (refocus.current === null) return;
    const grip = gripAt(refocus.current);
    refocus.current = null;
    if (grip && document.activeElement !== grip) grip.focus({ preventScroll: true });
  });

  const drop = useCallback(
    (current: Lift, keep: boolean, keepFocus = true) => {
      setLift(null);
      if (keepFocus) refocus.current = keep ? current.to : current.from;
      const name = latest.current.nameAt(current.from);
      if (keep && current.to !== current.from) {
        latest.current.onMove(current.from, current.to);
        announce(t(`${key}.dropped`, { name, position: current.to + 1 }));
      } else {
        announce(t(`${key}.cancelled`, { name, position: current.from + 1 }));
      }
    },
    [t],
  );

  const endDrag = useCallback(
    (commit: boolean) => {
      const current = session.current;
      const last = shownDrag.current;
      session.current = null;
      setDrag(null);
      if (!current?.isActive) return;
      if (commit && last && last.to !== last.from) {
        // The new order glides every row into place, this one from under the pointer: the list
        // measures it there before its offset goes.
        latest.current.onMove(last.from, last.to);
        const row = current.row;
        window.setTimeout(() => row?.style.removeProperty('--_dy'), 0);
      } else {
        current.row?.style.removeProperty('--_dy');
        settleBack(current.row, current.dy);
      }
    },
    [setDrag],
  );

  useEffect(() => {
    if (!drag) return;
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        endDrag(false);
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [drag, endDrag]);

  useEffect(() => {
    const move = (event: globalThis.PointerEvent) => {
      const current = session.current;
      if (!current || event.pointerId !== current.pointer) return;
      if (event.buttons === 0) {
        endDrag(false);
        return;
      }
      const dy = event.clientY - current.startY;
      if (!current.isActive) {
        if (Math.abs(dy) < SLOP_PX) return;
        current.isActive = true;
      }
      current.dy = dy;
      current.row?.style.setProperty('--_dy', `${dy}px`);
      const to = landingAt(current.rects, current.from, event.clientY);
      if (shownDrag.current?.to === to) return;
      setDrag({
        from: current.from,
        to,
        line: lineAt(current.rects, current.from, to, current.boxTop),
      });
    };
    const up = (event: globalThis.PointerEvent) => {
      if (session.current && event.pointerId === session.current.pointer) endDrag(true);
    };
    const cancel = (event: globalThis.PointerEvent) => {
      if (session.current && event.pointerId === session.current.pointer) endDrag(false);
    };
    const lost = () => {
      if (session.current) endDrag(false);
    };
    const hidden = () => {
      if (document.visibilityState === 'hidden') lost();
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', cancel);
    window.addEventListener('blur', lost);
    document.addEventListener('visibilitychange', hidden);
    return () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', cancel);
      window.removeEventListener('blur', lost);
      document.removeEventListener('visibilitychange', hidden);
    };
  }, [endDrag, setDrag]);

  const onPointerDown = (index: number) => (event: PointerEvent<HTMLElement>) => {
    if (event.button !== 0 || isDisabled || count < 2 || lift || !box.current) return;
    const rows = [...box.current.querySelectorAll<HTMLElement>(ROW)];
    session.current = {
      pointer: event.pointerId,
      from: index,
      startY: event.clientY,
      dy: 0,
      row: rows[index] ?? null,
      rects: rows.map((row) => row.getBoundingClientRect()),
      boxTop: box.current.getBoundingClientRect().top,
      isActive: false,
    };
  };

  const onKeyDown = (index: number) => (event: KeyboardEvent<HTMLElement>) => {
    if (isDisabled || count < 2 || event.nativeEvent.isComposing) return;
    const isToggle = event.key === ' ' || event.key === 'Enter';
    if (!lift) {
      if (!isToggle) return;
      event.preventDefault();
      setLift({ from: index, to: index });
      announce(
        t(`${key}.lifted`, {
          name: latest.current.nameAt(index),
          position: index + 1,
          total: count,
        }),
      );
      return;
    }
    if (event.key === 'Escape') {
      // Puts the row back; the sheet stays open.
      event.preventDefault();
      event.stopPropagation();
      drop(lift, false);
      return;
    }
    if (isToggle) {
      event.preventDefault();
      drop(lift, true);
      return;
    }
    const to = keyTarget(event.key, lift.to, count);
    if (to === null) return;
    event.preventDefault();
    if (to === lift.to) return;
    setLift({ ...lift, to });
    announce(t(`${key}.moved`, { name: latest.current.nameAt(lift.from), position: to + 1 }));
  };

  /** Leaving the grip for another control puts the row down where it is now. */
  const onBlur = (event: FocusEvent<HTMLElement>) => {
    if (!lift || !event.relatedTarget) return;
    if ((event.relatedTarget as Element).closest?.(GRIP) === event.currentTarget) return;
    drop(lift, true, false);
  };

  const gripProps = (index: number) => ({
    'data-check-grip': '',
    'aria-describedby': hintId,
    disabled: isDisabled || count < 2,
    onPointerDown: onPointerDown(index),
    onKeyDown: onKeyDown(index),
    onBlur,
  });

  return { lift, drag, hintId, gripProps };
}

/** The handle a row is moved by: dragged, or lifted and moved with the keyboard. */
export function ReorderGrip({
  label,
  isLifted,
  ...props
}: ReturnType<ReturnType<typeof useCheckListReorder>['gripProps']> & {
  label: string;
  isLifted: boolean;
}) {
  return (
    <button
      type="button"
      className={styles.grip}
      aria-label={label}
      data-lifted={isLifted || undefined}
      {...props}
    >
      <GripVertical aria-hidden="true" />
    </button>
  );
}

/** How to move a row with the keyboard, for every grip of the list to point at. */
export function ReorderHint({ id }: { id: string }) {
  const { t } = useTranslation();
  return (
    <span id={id} className="visually-hidden">
      {t('teamsSettings.file.checkList.gripHint')}
    </span>
  );
}
