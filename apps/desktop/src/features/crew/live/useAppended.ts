import { useRef } from 'react';

/**
 * Which of `ids` were added at the end after the list was first read (`isRead`): the rows a
 * conversation grows by, which come in gently. Rows there when it was read, and earlier rows
 * brought in above, just show. Rows are drawn by another component here, so this answers by id
 * instead of wrapping them as `useListMotion` would.
 */
export function useAppended(ids: readonly string[], isRead: boolean): (id: string) => boolean {
  const seen = useRef<Set<string> | null>(null);
  const appended = useRef(new Set<string>());
  if (isRead) {
    if (seen.current === null) {
      seen.current = new Set(ids);
    } else {
      let lastSeen = -1;
      ids.forEach((id, index) => {
        if (seen.current?.has(id)) lastSeen = index;
      });
      ids.forEach((id, index) => {
        if (seen.current?.has(id)) return;
        seen.current?.add(id);
        if (index > lastSeen) appended.current.add(id);
      });
    }
  }
  const fresh = appended.current;
  return (id) => fresh.has(id);
}
