// Which file a picture in the conversation was read from. What the tool gave back does not say: the
// calls drawn around it do, each found by the item its part of the row draws.
import { createContext, useContext } from 'react';
import type { ToolItem } from '../chatModel';
import { FindScopeContext } from '../find/findReveal';

/** The calls of the row around; null where they are not known. */
export const ReadCallsContext = createContext<readonly ToolItem[] | null>(null);

/** The file as Linux names it, or null. */
export function useReadPath(): string | null {
  const calls = useContext(ReadCallsContext);
  const scope = useContext(FindScopeContext);
  const input = calls?.find((call) => scope?.includes(call.id))?.input;
  if (typeof input !== 'object' || input === null || !('file_path' in input)) return null;
  const { file_path: path } = input;
  return typeof path === 'string' && path.startsWith('/') ? path : null;
}
