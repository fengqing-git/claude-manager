import type { CSSProperties, KeyboardEventHandler, ReactNode, RefObject } from 'react';
import styles from './SidePanel.module.css';

/**
 * A panel at the chat's right edge: beside the conversation where there is room, over it where
 * there isn't. Its slot only reserves the room, so going wide never reflows what is behind it.
 */
export function SidePanel({
  slotRef,
  width,
  isOpen,
  isNarrow,
  isWide,
  label,
  closeLabel,
  onClose,
  onKeyDownCapture,
  children,
}: {
  slotRef: RefObject<HTMLDivElement | null>;
  width: number;
  isOpen: boolean;
  isNarrow: boolean;
  isWide?: boolean;
  label: string;
  closeLabel: string;
  onClose: () => void;
  onKeyDownCapture: KeyboardEventHandler;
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
        inert={!isOpen}
      >
        <aside className={styles.panel} aria-label={label} onKeyDownCapture={onKeyDownCapture}>
          {children}
        </aside>
      </div>
    </>
  );
}
