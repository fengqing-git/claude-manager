// Tabs whose version 1 waiting messages went back in the box: they are not handed to the
// daemon's queue as well when the tab goes on there.
const putBack = new Set<string>();

export function noteWaitingPutBack(tabId: string): void {
  putBack.add(tabId);
}

/** Whether they were put back, said once. */
export function takeWaitingPutBack(tabId: string): boolean {
  return putBack.delete(tabId);
}

export function forgetWaitingPutBack(tabId: string): void {
  putBack.delete(tabId);
}
