import { useRouterState } from '@tanstack/react-router';
import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { PluginGrant } from '@/ipc/types';
import { canAnimate, motionDuration } from '@/lib/motion/tokens';
import styles from './GrantBar.module.css';
import { SessionBar } from './SessionBar';
import { useCallPerson } from './useCallPerson';
import { useEndGrant } from './useEndGrant';
import { useGrants } from './useGrants';

/**
 * An element of the page's own, ahead of everything else in it: the first stop of the Tab key.
 * React Aria leaves what is marked so in reach while a dialog is open. It is there from the
 * start, as what joins the page under an open dialog would be out of reach with the rest.
 */
function useTopLayer(): HTMLElement {
  const [layer] = useState(() => {
    const element = document.createElement('div');
    element.dataset.reactAriaTopLayer = 'true';
    return element;
  });
  useLayoutEffect(() => {
    document.body.prepend(layer);
    return () => layer.remove();
  }, [layer]);
  return layer;
}

/**
 * Keeps the bar over the page as the sidebar beside it slides, is dragged or hides. Each screen
 * brings a page of its own; leaving, one shrinks to nothing, which is heard as well.
 */
function useOverPage(bar: RefObject<HTMLElement | null>, isShown: boolean): void {
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  // biome-ignore lint/correctness/useExhaustiveDependencies: another address may have another page.
  useLayoutEffect(() => {
    if (!isShown) return;
    let page: HTMLElement | null = null;
    const place = () => {
      if (!page?.isConnected) {
        if (page) observer.unobserve(page);
        page = document.getElementById('main');
        if (page) observer.observe(page);
      }
      const start = page?.getBoundingClientRect().left ?? 0;
      bar.current?.style.setProperty('--_page-start', `${start}px`);
    };
    const observer = new ResizeObserver(place);
    place();
    return () => observer.disconnect();
  }, [bar, isShown, pathname]);
}

/** The last session shown, kept a moment after it ends so the bar can leave. */
function useLeaving(active: PluginGrant | null, bar: RefObject<HTMLElement | null>) {
  const [shown, setShown] = useState(active);
  if (active && active !== shown) setShown(active);
  const isLeaving = active === null && shown !== null;
  useEffect(() => {
    if (!isLeaving) return;
    const duration = canAnimate(bar.current) ? motionDuration('micro') : 0;
    const timer = setTimeout(() => setShown(null), duration);
    return () => clearTimeout(timer);
  }, [isLeaving, bar]);
  return { shown, isLeaving };
}

/** Leaving, the bar hands the keyboard back to where it took it from, or to the page's title. */
function useReturnFocus(layer: HTMLElement, isLeaving: boolean): void {
  const before = useRef<EventTarget | null>(null);
  useEffect(() => {
    const remember = ({ relatedTarget }: FocusEvent) => {
      const isInside = relatedTarget instanceof Node && layer.contains(relatedTarget);
      if (!isInside) before.current = relatedTarget;
    };
    layer.addEventListener('focusin', remember);
    return () => layer.removeEventListener('focusin', remember);
  }, [layer]);
  useLayoutEffect(() => {
    if (!isLeaving || !layer.contains(document.activeElement)) return;
    const from = before.current;
    const target =
      from instanceof HTMLElement && from.isConnected
        ? from
        : document.querySelector<HTMLElement>('#main h1[data-page-title]');
    target?.focus({ preventScroll: true });
  }, [layer, isLeaving]);
}

/**
 * The bar of the main window, over every page and dialog, for as long as someone else operates
 * this computer. The window makes room for it (`--top-bar`), so it covers nothing either. A
 * window that is hidden as they start comes back, as nobody could see the bar otherwise.
 */
export function GrantBar() {
  const callPerson = useCallPerson();
  const layer = useTopLayer();
  const bar = useRef<HTMLDivElement>(null);
  const active = useGrants().find((grant) => grant.state === 'active') ?? null;
  const { shown, isLeaving } = useLeaving(active, bar);
  const { isEnding, end } = useEndGrant(shown);
  useReturnFocus(layer, isLeaving);
  const isActive = active !== null;
  useOverPage(bar, shown !== null);

  useLayoutEffect(() => {
    if (!isActive) return;
    const root = document.documentElement;
    root.dataset.topBar = '';
    return () => {
      delete root.dataset.topBar;
    };
  }, [isActive]);

  useEffect(() => {
    if (isActive) callPerson().catch(() => {});
  }, [isActive, callPerson]);

  if (!shown) return null;
  return createPortal(
    <div
      ref={bar}
      className={styles.place}
      data-leaving={isLeaving || undefined}
      inert={isLeaving || undefined}
    >
      <SessionBar grant={shown} isEnding={isEnding} onEnd={end} isTitleBar />
    </div>,
    layer,
  );
}
