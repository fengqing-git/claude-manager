import { useState } from 'react';

/**
 * What a menu lists while it is open: `value` as it was when it opened, so nothing moves under
 * the pointer; what came meanwhile shows the next time. One that opened with nothing to list
 * fills in as soon as there is something.
 */
export function useAsOpened<T>(value: T, isOpen: boolean, isBlank: (value: T) => boolean): T {
  const [opened, setOpened] = useState({ isOpen, value });
  const isOpening = isOpen && !opened.isOpen;
  const isFilling = isOpen && isBlank(opened.value) && !isBlank(value);
  if (opened.isOpen === isOpen && !isFilling) return opened.value;
  // While it closes it keeps what it showed.
  const next = { isOpen, value: isOpening || isFilling ? value : opened.value };
  setOpened(next);
  return next.value;
}
