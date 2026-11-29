import type { KeyboardEvent } from 'react';

/** A key that only confirms a Chinese candidate. WebKit reports some of them by keyCode alone. */
export function isComposing(event: KeyboardEvent): boolean {
  return event.nativeEvent.isComposing || event.keyCode === 229;
}
