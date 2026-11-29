import { describe, expect, it, vi } from 'vitest';
import {
  dismissAnnouncement,
  dismissDesktopListTip,
  dismissDesktopSeatNotice,
  dismissLocationBanner,
  dismissOneSideTip,
  getUiPreferences,
  MAX_DISMISSED_ANNOUNCEMENTS,
  setBothSidesReminder,
  setStartWith,
  setUiPreferences,
  withAccount,
} from './uiPreferences';

const KEY = 'cm:ui-preferences';

function storedElsewhere(value: unknown) {
  localStorage.setItem(KEY, JSON.stringify(value));
  window.dispatchEvent(new StorageEvent('storage', { key: KEY }));
}

describe('interface preferences', () => {
  it('keep a choice per account and forget it again', () => {
    setUiPreferences({ followProxyRegion: withAccount({}, 'a', true) });
    expect(getUiPreferences().followProxyRegion).toEqual({ a: true });
    setUiPreferences({
      followProxyRegion: withAccount(getUiPreferences().followProxyRegion, 'a', undefined),
    });
    expect(getUiPreferences().followProxyRegion).toEqual({});
  });

  it('follow changes another page of the app made, and drop nonsense values', () => {
    storedElsewhere({ followProxyRegion: { a: true, b: 'yes' }, sidebarWidth: 99_999 });
    expect(getUiPreferences().followProxyRegion).toEqual({ a: true });
    expect(getUiPreferences().sidebarWidth).toBeNull();
  });

  it('load what an earlier version stored, leaving its retired keys behind', () => {
    storedElsewhere({
      sidebarWidth: 260,
      followProxyRegion: { a: true },
      phonePanels: { a: true },
      phonePanelWidths: { a: 420 },
      phoneWindowsOnTop: { a: true },
      phoneFileLocations: { a: { place: 'downloads', folder: null } },
      phoneFileViews: { downloads: 'grid' },
      phoneFileSort: 'name',
    });
    expect(getUiPreferences()).toEqual({
      reduceTransparency: false,
      sidebarCollapsed: false,
      sidebarWidth: 260,
      conversationsCollapsed: false,
      conversationsWidth: null,
      boardListWidth: null,
      followProxyRegion: { a: true },
      dismissedAnnouncements: [],
      locationBannerDismissed: false,
      desktopListTipDismissed: false,
      desktopSeatNoticeDismissed: {},
      startWith: {},
      bothSidesReminderOff: {},
      oneSideTipDismissed: false,
    });
    setUiPreferences({ reduceTransparency: true });
    expect(Object.keys(JSON.parse(localStorage.getItem(KEY) ?? '{}')).sort()).toEqual([
      'boardListWidth',
      'bothSidesReminderOff',
      'conversationsCollapsed',
      'conversationsWidth',
      'desktopListTipDismissed',
      'desktopSeatNoticeDismissed',
      'dismissedAnnouncements',
      'followProxyRegion',
      'locationBannerDismissed',
      'oneSideTipDismissed',
      'reduceTransparency',
      'sidebarCollapsed',
      'sidebarWidth',
      'startWith',
    ]);
  });

  it('remember a closed company-seat reminder per account', () => {
    storedElsewhere({ desktopSeatNoticeDismissed: { a: true, b: 'yes' } });
    expect(getUiPreferences().desktopSeatNoticeDismissed).toEqual({ a: true });
    dismissDesktopSeatNotice('c');
    expect(getUiPreferences().desktopSeatNoticeDismissed).toEqual({ a: true, c: true });
  });

  it('remember which side each account starts on, and nothing but the two sides', () => {
    storedElsewhere({ startWith: { a: 'desktop', b: 'terminal', c: 'both', d: true } });
    expect(getUiPreferences().startWith).toEqual({ a: 'desktop', b: 'terminal' });
    setStartWith('b', 'desktop');
    setStartWith('a', undefined);
    expect(getUiPreferences().startWith).toEqual({ b: 'desktop' });
  });

  it('remember per account that both sides need no reminder, until it is turned back on', () => {
    storedElsewhere({ bothSidesReminderOff: { a: true, b: 'no' } });
    expect(getUiPreferences().bothSidesReminderOff).toEqual({ a: true });
    setBothSidesReminder('c', false);
    setBothSidesReminder('a', true);
    expect(getUiPreferences().bothSidesReminderOff).toEqual({ c: true });
  });

  it('remember for good that the tip on one side at a time was closed', () => {
    storedElsewhere({ oneSideTipDismissed: 'yes' });
    expect(getUiPreferences().oneSideTipDismissed).toBe(false);
    dismissOneSideTip();
    expect(JSON.parse(localStorage.getItem(KEY) ?? '{}').oneSideTipDismissed).toBe(true);
  });

  it('remember the conversation list’s width only within its limits', () => {
    storedElsewhere({ conversationsWidth: 300, conversationsCollapsed: true });
    expect(getUiPreferences()).toMatchObject({
      conversationsWidth: 300,
      conversationsCollapsed: true,
    });
    storedElsewhere({ conversationsWidth: 9000, conversationsCollapsed: 'yes' });
    expect(getUiPreferences()).toMatchObject({
      conversationsWidth: null,
      conversationsCollapsed: false,
    });
  });

  it('remember the 協作 list’s width only within its limits', () => {
    storedElsewhere({ boardListWidth: 520 });
    expect(getUiPreferences().boardListWidth).toBe(520);
    storedElsewhere({ boardListWidth: 120 });
    expect(getUiPreferences().boardListWidth).toBeNull();
    storedElsewhere({ boardListWidth: '520' });
    expect(getUiPreferences().boardListWidth).toBeNull();
  });

  it('keep a sidebar hidden by an earlier version hidden', () => {
    storedElsewhere({ sidebarHidden: true });
    expect(getUiPreferences().sidebarCollapsed).toBe(true);
    storedElsewhere({});
    expect(getUiPreferences().sidebarCollapsed).toBe(false);
  });

  it('remember closed announcements, only the latest ones, and nothing that isn’t an id', () => {
    setUiPreferences({ dismissedAnnouncements: [] });
    dismissAnnouncement('a');
    dismissAnnouncement('b');
    dismissAnnouncement('a');
    expect(getUiPreferences().dismissedAnnouncements).toEqual(['b', 'a']);
    for (let index = 0; index < MAX_DISMISSED_ANNOUNCEMENTS + 5; index += 1) {
      dismissAnnouncement(`n${index}`);
    }
    const kept = getUiPreferences().dismissedAnnouncements;
    expect(kept).toHaveLength(MAX_DISMISSED_ANNOUNCEMENTS);
    expect(kept.at(-1)).toBe(`n${MAX_DISMISSED_ANNOUNCEMENTS + 4}`);

    storedElsewhere({ dismissedAnnouncements: ['ok', 3, '', null, 'x'.repeat(300)] });
    expect(getUiPreferences().dismissedAnnouncements).toEqual(['ok']);
    storedElsewhere({ dismissedAnnouncements: 'ok' });
    expect(getUiPreferences().dismissedAnnouncements).toEqual([]);
  });

  it('remember for good that the suggestion to move the app was closed', () => {
    setUiPreferences({ locationBannerDismissed: false });
    dismissLocationBanner();
    expect(getUiPreferences().locationBannerDismissed).toBe(true);
    expect(JSON.parse(localStorage.getItem(KEY) ?? '{}').locationBannerDismissed).toBe(true);

    storedElsewhere({ locationBannerDismissed: 'yes' });
    expect(getUiPreferences().locationBannerDismissed).toBe(false);
    storedElsewhere({ locationBannerDismissed: true });
    expect(getUiPreferences().locationBannerDismissed).toBe(true);
  });

  it('remember for good that the tip on Claude Desktop’s list was closed', () => {
    setUiPreferences({ desktopListTipDismissed: false });
    dismissDesktopListTip();
    expect(getUiPreferences().desktopListTipDismissed).toBe(true);
    expect(JSON.parse(localStorage.getItem(KEY) ?? '{}').desktopListTipDismissed).toBe(true);

    storedElsewhere({ desktopListTipDismissed: 'yes' });
    expect(getUiPreferences().desktopListTipDismissed).toBe(false);
    storedElsewhere({ desktopListTipDismissed: true });
    expect(getUiPreferences().desktopListTipDismissed).toBe(true);
  });

  it('survive storage that can’t be read', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('denied');
    });
    window.dispatchEvent(new StorageEvent('storage', { key: KEY }));
    expect(getUiPreferences().followProxyRegion).toEqual({});
    expect(getUiPreferences().sidebarCollapsed).toBe(false);
  });
});
