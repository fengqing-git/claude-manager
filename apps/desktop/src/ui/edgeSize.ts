/** Arrow keys move the edge this far, or `BIG_STEP` with ⇧. */
const STEP = 16;
const BIG_STEP = 64;

/** A side column's width, and whether it is folded away. */
export interface EdgeSize {
  /** The column's width, kept while it is hidden so showing it returns to it. */
  width: number;
  collapsed: boolean;
}

/** How narrow and wide a column can be dragged, and the width a double-click returns to. */
export interface WidthLimits {
  min: number;
  default: number;
  max: number;
}

/** How wide the column looks right now. */
export function shownWidth(size: EdgeSize): number {
  return size.collapsed ? 0 : size.width;
}

function clamp(width: number, limits: WidthLimits): number {
  return Math.round(Math.min(limits.max, Math.max(limits.min, width)));
}

/**
 * Where dragging the edge to `raw` pixels leaves the column. Past half its narrowest width it
 * hides, like a Finder sidebar; the width it had is kept for showing it again. A column that
 * can't hide stops at its narrowest.
 */
export function sizeForDrag(
  raw: number,
  start: EdgeSize,
  limits: WidthLimits,
  canHide = true,
): EdgeSize {
  if (canHide && raw < limits.min / 2) return { width: start.width, collapsed: true };
  return { width: clamp(raw, limits), collapsed: false };
}

/**
 * What a key on the focused edge does: ← and → resize (⇧ for bigger steps) and ← at the narrow
 * end hides the column, Home and End go to the extremes, Return hides it. A column that can't
 * hide answers only the resizing keys.
 */
export function sizeForKey(
  key: string,
  shiftKey: boolean,
  size: EdgeSize,
  limits: WidthLimits,
  canHide = true,
): EdgeSize | null {
  if (size.collapsed) return null;
  const step = shiftKey ? BIG_STEP : STEP;
  switch (key) {
    case 'ArrowLeft':
      if (canHide && size.width <= limits.min) return { ...size, collapsed: true };
      return { width: clamp(size.width - step, limits), collapsed: false };
    case 'ArrowRight':
      return { width: clamp(size.width + step, limits), collapsed: false };
    case 'Home':
      return { width: limits.min, collapsed: false };
    case 'End':
      return { width: limits.max, collapsed: false };
    case 'Enter':
      return canHide ? { ...size, collapsed: true } : null;
    default:
      return null;
  }
}
