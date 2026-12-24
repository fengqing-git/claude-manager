import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { i18n } from '@/i18n';
import { apiError } from '@/ipc/errors';
import { toastQueue } from '@/ui/Toast';
import { sayOpened } from './bulkToasts';
import type { OpenEnd } from './openRun';

const NOTHING: OpenEnd = { opened: 0, failed: [], left: 0, stop: null };
const goToAccount = vi.fn();
const subject = { slot: 1, account: 'Work', proxyHidden: false, goToAccount };
const terminal = () => useTerminalStore.getState();
const said = () => toastQueue.visibleToasts[0]?.content;
const taking = (session: string) =>
  terminal().openTab(1, 'claude', '/work/app', { chat: true, resume: session });

beforeEach(() => i18n.changeLanguage('zh-TW'));
afterEach(() => {
  toastQueue.clear();
  terminal().closeAll();
  goToAccount.mockClear();
});

describe('what is said once a folder’s conversations opened', () => {
  it('tells an account that would not start from one that stopped', () => {
    sayOpened({ ...NOTHING, left: 4, stop: { kind: 'accountFailed' } }, subject);
    expect(said()).toMatchObject({
      title: '「Work」的沙箱沒能啟動',
      description: '一段都沒有開啟，還有 4 段。',
    });
    toastQueue.clear();
    sayOpened({ ...NOTHING, opened: 2, left: 2, stop: { kind: 'accountDown' } }, subject);
    expect(said()).toMatchObject({
      title: '「Work」的沙箱停了',
      description: '已開啟 2 段，還有 2 段沒有開啟。',
    });
  });

  it('says why the account did not come up, and names no proxy the company manages', () => {
    const error = apiError('proxy_timeout', 'no answer', { proxy: 'managed-1' });
    const end: OpenEnd = { ...NOTHING, left: 3, stop: { kind: 'refused', error } };
    sayOpened(end, subject);
    expect(said()?.title).toContain('managed-1');
    toastQueue.clear();
    sayOpened(end, { ...subject, proxyHidden: true });
    expect(said()?.title).toContain('公司代理伺服器');
    expect(said()?.description).toBe(
      '一段都沒有開啟，還有 3 段。這個代理由公司管理，請聯絡管理員。',
    );
  });

  it('tells the ones that took too long from those that could not open', () => {
    const failed = [
      { session: 's1', title: 'One', tabId: 'tab-1' },
      { session: 's2', title: 'Two', tabId: 'tab-2', isSlow: true as const },
    ];
    sayOpened({ ...NOTHING, opened: 3, failed }, subject);
    expect(said()).toMatchObject({
      title: '2 段對話沒能開啟',
      description: '沒能開啟的：「One」。等了兩分鐘還沒啟動好的：「Two」。其餘 3 段已經開啟。',
    });
  });

  it('leads to one that did not open, on its account’s page', () => {
    const tabId = taking('s1');
    const other = taking('s2');
    terminal().updateTab(tabId, { phase: 'failed' });
    sayOpened({ ...NOTHING, failed: [{ session: 's1', title: 'One', tabId }] }, subject);
    expect(terminal().active[1]).toBe(other);
    expect(goToAccount).not.toHaveBeenCalled();
    said()?.action?.onAction();
    expect(terminal().active[1]).toBe(tabId);
    expect(goToAccount).toHaveBeenCalledOnce();
  });

  it('leads to the tab it was tried again in', () => {
    const tabId = taking('s1');
    sayOpened({ ...NOTHING, failed: [{ session: 's1', title: 'One', tabId }] }, subject);
    terminal().closeTab(tabId);
    const again = taking('s1');
    taking('s2');
    said()?.action?.onAction();
    expect(terminal().active[1]).toBe(again);
  });
});
