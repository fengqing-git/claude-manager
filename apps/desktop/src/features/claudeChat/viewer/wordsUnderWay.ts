// A tab's words while they are neither in its box nor in the queue it shows: a message on its way
// to the daemon, or one on its way back. A tab that closed now would lose them.
const underWay = new Map<string, number>();

export function areWordsUnderWay(tabId: string): boolean {
  return underWay.has(tabId);
}

/** The tab's words count as under way until `moving` settles. */
export async function whileUnderWay<T>(tabId: string, moving: Promise<T>): Promise<T> {
  underWay.set(tabId, (underWay.get(tabId) ?? 0) + 1);
  try {
    return await moving;
  } finally {
    const others = (underWay.get(tabId) ?? 1) - 1;
    if (others > 0) underWay.set(tabId, others);
    else underWay.delete(tabId);
  }
}
