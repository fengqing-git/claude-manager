import { useEffect, useRef } from 'react';

/** Runs `go` once, as soon as it is given. */
export function useOnce(go: (() => void) | null): void {
  const isDone = useRef(false);
  useEffect(() => {
    if (!go || isDone.current) return;
    isDone.current = true;
    go();
  });
}
