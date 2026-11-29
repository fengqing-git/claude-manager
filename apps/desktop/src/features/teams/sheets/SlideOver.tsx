import { type CSSProperties, type ReactNode, useEffect, useId, useSyncExternalStore } from 'react';
import { Dialog, Modal, ModalOverlay } from 'react-aria-components';
import { classNames } from '@/ui/classNames';
import styles from './SlideOver.module.css';

interface Layer {
  id: string;
  width: number;
}

/** The open sheets, the top one last: a sheet under another steps back. */
let open: readonly Layer[] = [];
const listeners = new Set<() => void>();

function setOpen(next: readonly Layer[]): void {
  open = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** How far it steps back past the edge of the sheet on top, so a strip of it still shows. */
const PEEK_PX = 24;

/**
 * Where this sheet stands among the open ones: how far it steps back under the sheet on top
 * (null when it is the top one), and whether it sits on another.
 */
function useStack(
  id: string,
  width: number,
  isOpen: boolean,
): { back: number | null; isOver: boolean } {
  useEffect(() => {
    if (!isOpen) return;
    setOpen([...open.filter((other) => other.id !== id), { id, width }]);
    return () => setOpen(open.filter((other) => other.id !== id));
  }, [id, width, isOpen]);
  const stack = useSyncExternalStore(subscribe, () => open);
  const at = stack.findIndex((layer) => layer.id === id);
  const top = stack.at(-1);
  if (at < 0 || !top || top.id === id) return { back: null, isOver: at > 0 };
  return { back: Math.max(0, top.width - width) + PEEK_PX, isOver: at > 0 };
}

/**
 * A sheet that slides in from the right over the page, on a scrim (v3「泳道」): a member's live
 * view, a task, the team file. Escape and a click on the scrim close it; the focus stays inside
 * while it is open and goes back where it was after. A sheet opened over another one (a task
 * from a member's view) lays its scrim lightly, and the one under it steps back a little.
 */
export function SlideOver({
  isOpen,
  onOpenChange,
  label,
  width = 560,
  className,
  children,
}: {
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  /** The dialog's name, said when it opens. */
  label: string;
  width?: number;
  className?: string;
  children: ReactNode | ((close: () => void) => ReactNode);
}) {
  const id = useId();
  const { back, isOver } = useStack(id, width, isOpen);
  return (
    <ModalOverlay
      data-modal-overlay
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      isDismissable
      className={styles.scrim}
      data-over={isOver || undefined}
    >
      <Modal
        className={classNames(styles.panel, className)}
        data-covered={back !== null || undefined}
        style={
          {
            '--_width': `${width}px`,
            ...(back !== null ? { '--_back': `${back}px` } : {}),
          } as CSSProperties
        }
      >
        <Dialog className={styles.dialog} aria-label={label}>
          {({ close }) => (typeof children === 'function' ? children(close) : children)}
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}
