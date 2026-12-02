import type { CSSProperties, KeyboardEventHandler, ReactNode, RefObject } from 'react';
import styles from './SidePanel.module.css';

/** The class an edge given to `SidePanel` takes, to sit on the panel's left line. */
export const SIDE_PANEL_EDGE = styles.edge;

/**
 * A panel at the chat's right edge: beside the conversation where there is room, over it where
 * there isn't. Its slot only reserves the room, so going wide never reflows what is behind it.
 */
export function SidePanel({
  slotRef,
  id,
  width,
  isOpen,
  isNarrow,
  isWide,
  label,
  closeLabel,
  onClose,
  onKeyDownCapture,
  edge,
  isResizing = false,
  children,
}: {
  slotRef: RefObject<HTMLDivElement | null>;
  /** The panel's id, for its edge to name what it resizes. */
  id?: string;
  width: number;
  isOpen: boolean;
  isNarrow: boolean;
  isWide?: boolean;
  label: string;
  closeLabel: string;
  onClose: () => void;
  onKeyDownCapture: KeyboardEventHandler;
  /** The edge that resizes it, on its left side while it lies beside the conversation. */
  edge?: ReactNode;
  /** Its edge is being dragged: its width follows at once instead of easing. */
  isResizing?: boolean;
  children: ReactNode;
}) {
  return (
    <>
      {isNarrow && isOpen && !isWide && (
        <button
          type="button"
          className={styles.scrim}
          tabIndex={-1}
          aria-label={closeLabel}
          onClick={onClose}
        />
      )}
      <div
        ref={slotRef}
        className={styles.slot}
        style={{ '--panel-width': `${width}px` } as CSSProperties}
        data-open={isOpen || undefined}
        data-narrow={isNarrow || undefined}
        data-wide={isWide || undefined}
        data-resizing={isResizing || undefined}
        inert={!isOpen}
      >
        <aside
          id={id}
          className={styles.panel}
          aria-label={label}
          onKeyDownCapture={onKeyDownCapture}
        >
          {edge}
          {children}
        </aside>
      </div>
    </>
  );
}
