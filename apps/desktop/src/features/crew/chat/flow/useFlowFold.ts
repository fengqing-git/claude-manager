// Whether the person folded the flow card down to its first line: one choice for every goal,
// kept across launches in this window's storage.
import { useCallback, useState } from 'react';

const KEY = 'cm:crew-flow-folded';

function read(): boolean {
  try {
    return localStorage.getItem(KEY) === '1';
  } catch {
    return false;
  }
}

export function useFlowFold(): [isFolded: boolean, setFolded: (isFolded: boolean) => void] {
  const [isFolded, setState] = useState(read);
  const setFolded = useCallback((next: boolean) => {
    setState(next);
    try {
      if (next) localStorage.setItem(KEY, '1');
      else localStorage.removeItem(KEY);
    } catch {
      // A full or blocked storage only costs the remembered fold.
    }
  }, []);
  return [isFolded, setFolded];
}
