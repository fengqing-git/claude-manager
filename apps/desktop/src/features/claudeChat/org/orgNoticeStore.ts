import { create } from 'zustand';

interface OrgNotices {
  /** This session has already said that its plugin folder was reinstalled. */
  isRepairTold: boolean;
}

const UNTOLD: OrgNotices = { isRepairTold: false };

interface OrgNoticeStore {
  tabs: Record<string, OrgNotices>;
}

/**
 * What each tab has been told about its organization. The chat view is drawn anew whenever the
 * person comes back to it from the terminal or another tab, so it cannot remember this itself.
 */
export const useOrgNoticeStore = create<OrgNoticeStore>()(() => ({ tabs: {} }));

function update(tabId: string, change: Partial<OrgNotices>): void {
  useOrgNoticeStore.setState((state) => ({
    tabs: { ...state.tabs, [tabId]: { ...(state.tabs[tabId] ?? UNTOLD), ...change } },
  }));
}

/** True once per session: the caller is the one to say that the folder was reinstalled. */
export function claimRepairNotice(tabId: string): boolean {
  if (useOrgNoticeStore.getState().tabs[tabId]?.isRepairTold) return false;
  update(tabId, { isRepairTold: true });
  return true;
}

/** A session whose folder was left alone: a later one that finds it changed says so again. */
export function rearmRepairNotice(tabId: string): void {
  if (useOrgNoticeStore.getState().tabs[tabId]?.isRepairTold) {
    update(tabId, { isRepairTold: false });
  }
}

export function forgetOrgNotices(tabId: string): void {
  useOrgNoticeStore.setState((state) => {
    const { [tabId]: _removed, ...tabs } = state.tabs;
    return { tabs };
  });
}
