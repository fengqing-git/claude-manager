import { type KeyboardEvent, type PointerEvent, useId, useRef } from 'react';
import styles from './EdgeResizer.module.css';
import {
  type EdgeSide,
  type EdgeSize,
  shownWidth,
  sizeForDrag,
  sizeForKey,
  type WidthLimits,
} from './edgeSize';

/** A drag starts once the pointer has moved this far, so a click or double-click isn't one. */
const DRAG_THRESHOLD = 3;

interface Drag {
  pointerId: number;
  startX: number;
  start: EdgeSize;
  size: EdgeSize;
  isMoving: boolean;
}

export interface EdgeResizerWords {
  /** The separator's name, such as "Resize sidebar". */
  name: string;
  /** What the mouse can do, shown on hover. */
  hint: string;
  /** What the keys do, for screen readers. */
  keys: string;
  /** Read out as the separator's value. */
  value: (size: EdgeSize) => string;
}

export interface EdgeResizerProps {
  /** The column's size as it shows now, including a drag in progress. */
  size: EdgeSize;
  limits: WidthLimits;
  /** The column it resizes. */
  controls: string;
  /** A drag is in progress. */
  isResizing: boolean;
  words: EdgeResizerWords;
  /** While dragging, as the pointer moves; `null` when the drag ends or is cancelled. */
  onPreview: (size: EdgeSize | null) => void;
  /** A size chosen by dragging, with the keys, or by double-clicking (`null`: the default). */
  onChange: (size: EdgeSize, width: number | null) => void;
  /** The keys hid the column, and with it this edge: focus goes to what brings it back. */
  onHiddenByKey?: () => void;
  /** Dragged or stepped past its narrow end, the column hides; `false` stops it there. */
  canHide?: boolean;
  /** Which side of the edge the column lies on (`start`: on its left). */
  side?: EdgeSide;
  /** `line`: a hairline that lights up along the whole edge, for columns with a divider. */
  look?: 'grip' | 'line';
  className?: string;
}

/**
 * The edge of a side column: drag it to resize the column, past the narrow end to hide it (when
 * it can hide); double-click to return to the default width. A focusable separator for the
 * keyboard and screen readers, valued in the width the column shows.
 */
export function EdgeResizer({
  size,
  limits,
  controls,
  isResizing,
  words,
  onPreview,
  onChange,
  onHiddenByKey,
  canHide = true,
  side = 'start',
  look = 'grip',
  className,
}: EdgeResizerProps) {
  const hintId = useId();
  const drag = useRef<Drag | null>(null);
  const width = shownWidth(size);

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    // No focus for the mouse: the focus ring is for those who reach the edge with Tab.
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = {
      pointerId: event.pointerId,
      startX: event.clientX,
      start: size,
      size,
      isMoving: false,
    };
  };

  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const current = drag.current;
    if (!current || event.pointerId !== current.pointerId) return;
    const moved = (event.clientX - current.startX) * (side === 'start' ? 1 : -1);
    if (!current.isMoving) {
      if (Math.abs(moved) < DRAG_THRESHOLD) return;
      current.isMoving = true;
    }
    const next = sizeForDrag(shownWidth(current.start) + moved, current.start, limits, canHide);
    // Pointer moves come at most once a frame already; no animation frame is waited for, as
    // WebKit runs none for a window that is not drawn.
    if (next.width === current.size.width && next.collapsed === current.size.collapsed) return;
    current.size = next;
    onPreview(next);
  };

  const finish = (event: PointerEvent<HTMLDivElement>, isDone: boolean) => {
    const current = drag.current;
    if (!current || event.pointerId !== current.pointerId) return;
    drag.current = null;
    if (!current.isMoving) return;
    onPreview(null);
    const { size: next, start } = current;
    if (isDone && (next.width !== start.width || next.collapsed !== start.collapsed)) {
      onChange(next, next.width);
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const next = sizeForKey(event.key, event.shiftKey, size, limits, canHide, side);
    if (!next) return;
    event.preventDefault();
    if (next.width === size.width && next.collapsed === size.collapsed) return;
    // Return on a column that can't hide is the double-click's reset: back to the default.
    onChange(next, event.key === 'Enter' && !canHide ? null : next.width);
    if (next.collapsed) onHiddenByKey?.();
  };

  return (
    <>
      {/* biome-ignore lint/a11y/useSemanticElements: a focusable, resizing separator has no element of its own */}
      <div
        role="separator"
        aria-orientation="vertical"
        aria-label={words.name}
        aria-controls={controls}
        aria-valuemin={limits.min}
        aria-valuemax={limits.max}
        aria-valuenow={width}
        aria-valuetext={words.value(size)}
        aria-describedby={hintId}
        tabIndex={0}
        title={words.hint}
        className={className ? `${styles.resizer} ${className}` : styles.resizer}
        data-dragging={isResizing || undefined}
        data-look={look}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={(event) => finish(event, true)}
        onPointerCancel={(event) => finish(event, false)}
        onLostPointerCapture={(event) => finish(event, false)}
        onDoubleClick={() => onChange({ width: limits.default, collapsed: false }, null)}
        onKeyDown={onKeyDown}
      >
        <span className={styles.grip} aria-hidden="true" />
        {isResizing && <span className={styles.shield} aria-hidden="true" />}
      </div>
      <span id={hintId} hidden>
        {words.keys}
      </span>
    </>
  );
}
