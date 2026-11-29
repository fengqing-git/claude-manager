import type { ChatItem } from '@/features/claudeChat/chatModel';
import { groupRows, type Row } from '@/features/claudeChat/transcript/rows';
import type { Entry } from './liveModel';

/** Rows as the chat draws them: its items grouped its way, the rows of our own where they fall. */
export function liveRows(entries: readonly Entry[]): Row[] {
  const rows: Row[] = [];
  let items: ChatItem[] = [];
  const flush = () => {
    if (items.length === 0) return;
    rows.push(...groupRows(items));
    items = [];
  };
  for (const entry of entries) {
    if (entry.kind === 'own') {
      flush();
      rows.push(entry);
    } else items.push(entry);
  }
  flush();
  return rows;
}

function isPlain(value: unknown): value is object {
  return (
    typeof value === 'object' && value !== null && Object.getPrototypeOf(value) === Object.prototype
  );
}

/** Equal field by field; a plain object inside, such as a turn's tokens, one level deeper. */
function sameFields(a: object, b: object, depth = 1): boolean {
  const keys = Object.keys(a);
  if (keys.length !== Object.keys(b).length) return false;
  return keys.every((key) => {
    const left: unknown = Reflect.get(a, key);
    const right: unknown = Reflect.get(b, key);
    if (left === right) return true;
    return depth > 0 && isPlain(left) && isPlain(right) && sameFields(left, right, depth - 1);
  });
}

/**
 * Items read afresh, with every one that did not change swapped for the one drawn before: what
 * its row worked out from it (a diff, a summary) still holds.
 */
export function keepUnchanged(
  entries: readonly Entry[],
  previous: ReadonlyMap<string, ChatItem>,
): { entries: Entry[]; items: Map<string, ChatItem> } {
  const items = new Map<string, ChatItem>();
  const kept = entries.map((entry): Entry => {
    if (entry.kind === 'own') return entry;
    const before = previous.get(entry.id);
    const item = before && sameFields(before, entry) ? before : entry;
    items.set(item.id, item);
    return item;
  });
  return { entries: kept, items };
}
