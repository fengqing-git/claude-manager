// Whether the person folded the flow card down to its first line: one choice for every goal,
// kept across launches in this window's storage. Crowded, the card is folded whatever they chose;
// opened there, it stays open until there is room again, and what they chose is left alone.
import { useCallback, useState } from 'react';

const KEY = 'cm:crew-flow-folded';

function read(): boolean {
  try {
    return localStorage.getItem(KEY) === '1';
  } catch {
    return false;
  }
}

export function useFlowFold(
  isCrowded: boolean,
): [isFolded: boolean, setFolded: (isFolded: boolean) => void] {
  const [isChosen, setChosen] = useState(read);
  const [isOpenedCrowded, setOpenedCrowded] = useState(false);
  if (!isCrowded && isOpenedCrowded) setOpenedCrowded(false);
  const setFolded = useCallback(
    (next: boolean) => {
      if (isCrowded) {
        setOpenedCrowded(!next);
        return;
      }
      setChosen(next);
      try {
        if (next) localStorage.setItem(KEY, '1');
        else localStorage.removeItem(KEY);
      } catch {
        // A full or blocked storage only costs the remembered fold.
      }
    },
    [isCrowded],
  );
  return [isCrowded ? !isOpenedCrowded : isChosen, setFolded];
}
