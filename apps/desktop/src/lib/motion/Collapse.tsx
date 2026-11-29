import { type CSSProperties, type ReactNode, useLayoutEffect, useRef, useState } from 'react';
import { classNames } from '@/ui/classNames';
import styles from './Collapse.module.css';
import { cancelMotion, fold, unfold } from './heights';
import { canAnimate } from './tokens';

export interface CollapseProps {
  /** Shown: it opens to its own height; hidden, it folds away and leaves the page. */
  isOpen: boolean;
  children: ReactNode;
  /**
   * The gap its parent leaves between children (`20px`, `var(--space-12)`), taken in as its own
   * space so the gap opens and closes with it instead of jumping.
   */
  gap?: string;
  className?: string;
}

/**
 * Content that a switch or a choice shows and hides, such as the rows a setting reveals. It
 * opens and folds smoothly and moves what follows with it; it is mounted only while shown or
 * folding away, and while folding it keeps showing what it showed last, so a notice whose
 * problem just went away doesn't empty before it closes. What it shows at first is simply there.
 */
export function Collapse({ isOpen, children, gap, className }: CollapseProps) {
  const [isMounted, setMounted] = useState(isOpen);
  const box = useRef<HTMLDivElement>(null);
  const shown = useRef(isOpen);
  const stop = useRef<(() => void) | null>(null);
  const lastShown = useRef(children);
  if (isOpen) lastShown.current = children;
  if (isOpen && !isMounted) setMounted(true);

  useLayoutEffect(() => {
    if (shown.current === isOpen) return;
    shown.current = isOpen;
    const element = box.current;
    stop.current?.();
    stop.current = null;
    if (!canAnimate(element)) {
      if (!isOpen) setMounted(false);
      return;
    }
    cancelMotion(element);
    element.style.overflow = '';
    if (isOpen) {
      const opening = unfold(element);
      stop.current = opening.finish;
    } else {
      stop.current = fold(element, () => {
        stop.current = null;
        setMounted(false);
      });
    }
  }, [isOpen]);

  useLayoutEffect(() => () => stop.current?.(), []);

  if (!isMounted) return null;
  const style = gap ? ({ '--collapse-gap': gap } as CSSProperties) : undefined;
  return (
    <div
      ref={box}
      className={classNames(styles.collapse, className)}
      data-gap={gap ? '' : undefined}
      style={style}
      inert={!isOpen || undefined}
    >
      {isOpen ? children : lastShown.current}
    </div>
  );
}
