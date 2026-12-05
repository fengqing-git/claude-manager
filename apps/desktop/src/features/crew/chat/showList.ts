// Asking for the task list from elsewhere on the page: in a narrow window it lies over the
// conversation, which opens it as it shows.

/** A request nobody takes in this long lapses. */
const PENDING_MS = 3000;

let askedAt: number | null = null;

export function requestList(): void {
  askedAt = Date.now();
}

/** Whether the list was just asked for; the request is then taken. */
export function takeListRequest(): boolean {
  const isWanted = askedAt !== null && Date.now() - askedAt <= PENDING_MS;
  askedAt = null;
  return isWanted;
}
