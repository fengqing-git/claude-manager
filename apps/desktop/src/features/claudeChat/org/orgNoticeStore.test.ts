import { beforeEach, describe, expect, it } from 'vitest';
import {
  claimRepairNotice,
  forgetOrgNotices,
  rearmRepairNotice,
  useOrgNoticeStore,
} from './orgNoticeStore';

beforeEach(() => useOrgNoticeStore.setState({ tabs: {} }));

describe('what a tab was told about its organization', () => {
  it('lets one caller say the folder was reinstalled, until a session finds it left alone', () => {
    expect(claimRepairNotice('a')).toBe(true);
    expect(claimRepairNotice('a')).toBe(false);
    expect(claimRepairNotice('b')).toBe(true);
    rearmRepairNotice('a');
    expect(claimRepairNotice('a')).toBe(true);
  });

  it('forgets a closed tab, and nothing of the others', () => {
    claimRepairNotice('a');
    claimRepairNotice('b');
    forgetOrgNotices('a');
    expect(useOrgNoticeStore.getState().tabs).toEqual({
      b: { isRepairTold: true },
    });
    expect(claimRepairNotice('a')).toBe(true);
  });

  it('leaves no entry behind for a tab that was never told anything', () => {
    rearmRepairNotice('a');
    forgetOrgNotices('a');
    expect(useOrgNoticeStore.getState().tabs).toEqual({});
  });
});
