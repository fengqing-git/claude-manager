import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Stays } from '../model/clocks';
import { without } from '../model/pile';
import type { Box, NoticeShell } from '../shell/shell';

/** The window's size, which only the screen it stands on decides. */
export function usePageSize(): { width: number; height: number } {
  const [size, setSize] = useState(() => ({
    width: window.innerWidth,
    height: window.innerHeight,
  }));
  useEffect(() => {
    const read = () => setSize({ width: window.innerWidth, height: window.innerHeight });
    read();
    window.addEventListener('resize', read);
    return () => window.removeEventListener('resize', read);
  }, []);
  return size;
}

/** The time, once a minute while anybody can see it. */
export function useMinutes(isSeen: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!isSeen) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 30_000);
    return () => window.clearInterval(timer);
  }, [isSeen]);
  return now;
}

/**
 * Tells the shell where clicks belong to the page. What grows or comes is told before it moves,
 * what shrinks or goes only once it is gone, so no click ever falls through a card in sight.
 */
export function useBoxes(
  shell: NoticeShell,
  boxes: readonly Box[],
  isMeasured: boolean,
  ms: number,
): void {
  const told = useRef<readonly Box[]>([]);
  const key = JSON.stringify(boxes);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key is all there is to them.
  useLayoutEffect(() => {
    if (!isMeasured) return;
    const all = [...boxes, ...without(told.current, boxes)];
    if (without(boxes, told.current).length > 0) {
      shell.layout(all);
      told.current = all;
    }
    if (all.length === boxes.length) return;
    const timer = window.setTimeout(() => {
      shell.layout(boxes);
      told.current = boxes;
    }, ms);
    return () => window.clearTimeout(timer);
  }, [shell, key, isMeasured, ms]);
}

/** Lets go of the cards whose time is up; it runs only while nobody is at them. */
export function useStays(
  stays: ReadonlyMap<string, number>,
  isRunning: boolean,
  onOver: (ids: readonly string[]) => void,
): void {
  const clock = useMemo(() => new Stays(), []);
  const latest = useRef(onOver);
  useLayoutEffect(() => {
    latest.current = onOver;
  }, [onOver]);
  useEffect(() => {
    let timer: number | undefined;
    const wait = () => {
      const next = clock.next();
      if (next !== null) timer = window.setTimeout(look, next + 1);
    };
    const look = () => {
      const over = clock.over(performance.now());
      if (over.length > 0) latest.current(over);
      else wait();
    };
    clock.update(stays, isRunning, performance.now());
    wait();
    return () => window.clearTimeout(timer);
  }, [clock, stays, isRunning]);
}
