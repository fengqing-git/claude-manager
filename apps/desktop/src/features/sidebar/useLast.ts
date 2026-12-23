import { useRef } from 'react';

/** What was last there, so a dialog's words stay as they are while it goes. */
export function useLast<T>(value: T | null): T | null {
  const last = useRef(value);
  if (value !== null) last.current = value;
  return last.current;
}
