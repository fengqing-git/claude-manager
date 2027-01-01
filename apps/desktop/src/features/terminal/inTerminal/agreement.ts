// The person agreed that what the app has at work in a conversation ends for the terminal that is
// about to go on with it. That goes to the background service with this one opening (`stopsWork`)
// and never again: opened anew, the terminal asks anew.
const agreed = new Set<string>();

/** `tabId`: the terminal's tab, before it connects. */
export function agreeFor(tabId: string): void {
  agreed.add(tabId);
}

/** What the tab's opening says of it. */
export function takeAgreement(tabId: string): { stopsWork?: true } {
  return agreed.delete(tabId) ? { stopsWork: true } : {};
}
