import { useRouterState } from '@tanstack/react-router';
import { type ReactNode, useLayoutEffect, useRef } from 'react';
import { classNames } from './classNames';
import styles from './PageLayout.module.css';

/** Where each page was scrolled to, by its address, for as long as the window lives. */
const scrolledTo = new Map<string, number>();

/** The page's address as the router settled on it. */
function usePageAddress(): string {
  return useRouterState({
    select: (state) => (state.resolvedLocation ?? state.location).pathname,
  });
}

/**
 * Coming back to a page finds it where it was left; another page starts at its top. Content
 * that is still arriving is waited for briefly, until the person scrolls themselves.
 */
function useScrollMemory(address: string) {
  const scroller = useRef<HTMLDivElement>(null);
  const shown = useRef<string | null>(null);
  useLayoutEffect(() => {
    const element = scroller.current;
    if (!element) return;
    const isReturn = shown.current !== null;
    shown.current = address;
    const target = scrolledTo.get(address) ?? (isReturn ? 0 : null);
    let isRestoring = target !== null;
    const restore = () => {
      if (!isRestoring || target === null) return;
      element.scrollTop = target;
      if (Math.abs(element.scrollTop - target) < 1) isRestoring = false;
    };
    restore();
    const growth =
      isRestoring && typeof ResizeObserver !== 'undefined' ? new ResizeObserver(restore) : null;
    if (element.firstElementChild) growth?.observe(element.firstElementChild);
    const giveUp = setTimeout(() => {
      isRestoring = false;
      growth?.disconnect();
    }, 1500);
    const remember = () => {
      if (!isRestoring) scrolledTo.set(address, element.scrollTop);
    };
    const takeOver = () => {
      isRestoring = false;
    };
    element.addEventListener('scroll', remember, { passive: true });
    element.addEventListener('wheel', takeOver, { passive: true });
    element.addEventListener('pointerdown', takeOver);
    element.addEventListener('keydown', takeOver);
    return () => {
      clearTimeout(giveUp);
      growth?.disconnect();
      element.removeEventListener('scroll', remember);
      element.removeEventListener('wheel', takeOver);
      element.removeEventListener('pointerdown', takeOver);
      element.removeEventListener('keydown', takeOver);
    };
  }, [address]);
  return scroller;
}

export interface PageLayoutProps {
  /** A `PageHeader`; it stays put while the content scrolls under it. */
  header?: ReactNode;
  /** `narrow` suits forms and settings; `regular` suits lists. */
  width?: 'narrow' | 'regular';
  children: ReactNode;
  className?: string;
}

/** A page: a fixed header line and scrolling content, both at one readable width. */
export function PageLayout({ header, width = 'regular', children, className }: PageLayoutProps) {
  const scroller = useScrollMemory(usePageAddress());
  return (
    <div className={styles.page} data-width={width}>
      {header && <div className={styles.header}>{header}</div>}
      <div ref={scroller} className={styles.scroller}>
        <div className={classNames(styles.content, className)}>{children}</div>
      </div>
    </div>
  );
}
