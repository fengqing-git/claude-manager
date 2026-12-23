import { useState } from 'react';

/** What a pointer is told at most: past it a script would cover the window. */
const MAX_CHARS = 1000;

/**
 * Words for a pointer that comes to rest on something, worked out as it comes. They are no
 * description: a screen reader is not read a whole script with every line.
 */
export function useHint(words: () => string) {
  const [hint, setHint] = useState('');
  return {
    title: hint.length > MAX_CHARS ? `${hint.slice(0, MAX_CHARS)}…` : hint || undefined,
    onPointerEnter: () => setHint(words()),
    onPointerLeave: () => setHint(''),
  };
}
