// Asking for the right column's list from elsewhere on the page: in a narrow window it opens over
// the conversation, and hidden it comes back.

/** A request nobody takes in this long lapses. */
const PENDING_MS = 3000;

let asked: { project: string; at: number } | null = null;
const followers = new Map<string, () => void>();

/** Asks for the list of `project`, whose 對話 shows or is about to. */
export function requestList(project: string): void {
  const show = followers.get(project);
  asked = show ? null : { project, at: Date.now() };
  show?.();
}

/** Calls `show` for each request for `project`, one made just before its 對話 showed included. */
export function followListRequests(project: string, show: () => void): () => void {
  const isAsked = asked?.project === project && Date.now() - asked.at <= PENDING_MS;
  followers.set(project, show);
  if (isAsked) {
    asked = null;
    show();
  }
  return () => {
    if (followers.get(project) === show) followers.delete(project);
  };
}
