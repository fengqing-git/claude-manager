import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { PairedPhone, RemoteLinkReason, RemoteLinkState, RemoteStatus } from '@/ipc/types';
import { linkLine } from './linkStatus';
import {
  formatCheck,
  formatCountdown,
  phoneNameProblem,
  phoneState,
  spokenCheck,
} from './phoneText';

const NOW = Date.parse('2026-11-21T10:00:00Z');
const t = i18n.getFixedT('zh-TW');

function phone(overrides: Partial<PairedPhone> = {}): PairedPhone {
  return {
    id: 'p1',
    name: 'Zoe 的 iPhone',
    platform: 'ios',
    appVersion: '1.0.3',
    pairedAt: '2026-11-12T10:00:00Z',
    lastSeenAt: '2026-11-21T08:00:00Z',
    isOnline: false,
    isConnected: false,
    isSignedOut: false,
    canSend: true,
    canAnswer: true,
    canUseFullAccess: false,
    canStartStop: false,
    canUseTerminal: false,
    hasTerminalApp: true,
    ...overrides,
  };
}

function status(
  state: RemoteLinkState,
  phones: PairedPhone[] = [phone()],
  retryAt?: string,
  reason?: RemoteLinkReason,
): RemoteStatus {
  return {
    isEnabled: state !== 'off',
    link: {
      state,
      since: '2026-11-21T09:59:00Z',
      ...(retryAt ? { retryAt } : {}),
      ...(reason ? { reason } : {}),
    },
    phones,
    isKeepingAwake: false,
    phoneLimit: 5,
  };
}

describe('the switch row', () => {
  it('says what the connection does in every state, with the button that fixes a pause', () => {
    const line = (
      state: RemoteLinkState,
      phones?: PairedPhone[],
      retryAt?: string,
      reason?: RemoteLinkReason,
    ) => linkLine(status(state, phones, retryAt, reason), NOW, t, false);

    expect(line('off')).toEqual({ text: null, tone: 'off', fix: null });
    expect(line('idle', [], undefined, 'noPhones')).toEqual({ text: null, tone: 'off', fix: null });
    expect(line('idle', [], undefined, 'signedOut').text).toBe('尚未登入會員');
    expect(line('idle', undefined, undefined, 'signedOut').text).toBe('尚未登入會員');
    expect(line('connecting').text).toBe('正在連線…');
    expect(line('connected')).toEqual({ text: '已連線', tone: 'ok', fix: null });
    expect(line('connected', [phone({ isOnline: true }), phone({ id: 'p2' })]).text).toBe(
      '已連線 · 1 支手機在線',
    );
    expect(line('retrying', undefined, '2026-11-21T10:00:10Z')).toEqual({
      text: '連不上伺服器，10 秒後重試',
      tone: 'danger',
      fix: 'retryNow',
    });
    expect(line('retrying', undefined, '2026-11-21T10:02:30Z').text).toBe(
      '連不上伺服器，3 分鐘後重試',
    );
    expect(line('retrying', undefined, '2026-11-21T09:59:59Z').text).toBe(
      '連不上伺服器，正在重試…',
    );
    expect(line('retrying', undefined, '2026-11-21T10:00:30Z', 'serverBusy').text).toBe(
      '伺服器忙碌中，30 秒後重試',
    );
    expect(line('retrying', undefined, '2026-11-21T10:05:00Z', 'deviceLimit')).toEqual({
      text: '同時連線的裝置太多，5 分鐘後重試',
      tone: 'danger',
      fix: 'retryNow',
    });
    expect(line('retrying', undefined, '2026-11-21T10:05:00Z', 'rejected').text).toBe(
      '伺服器不接受連線，5 分鐘後重試',
    );
    expect(line('replaced')).toMatchObject({
      text: '這台電腦在別處連上了，已暫停',
      fix: 'reconnect',
    });
    expect(line('keychainFailed')).toMatchObject({ text: '無法讀取鑰匙圈', fix: 'retry' });
    expect(linkLine(status('keychainFailed'), NOW, t, true).text).toBe('無法讀取認證管理員');
  });

  it('says the server paused phone remote, counting down to its retry with 立即重試 next to it', () => {
    const paused = (retryAt: string, language = t) =>
      linkLine(status('retrying', undefined, retryAt, 'phoneRemoteOff'), NOW, language, false);
    expect(paused('2026-11-21T11:00:00Z')).toEqual({
      text: '手機遙控暫停中，60 分鐘後重試',
      tone: 'warn',
      fix: 'retryNow',
    });
    expect(paused('2026-11-21T10:00:20Z').text).toBe('手機遙控暫停中，20 秒後重試');
    expect(paused('2026-11-21T11:00:00Z', i18n.getFixedT('en')).text).toBe(
      'Phone remote is paused, retrying in 60 minutes',
    );
    expect(paused('2026-11-21T11:00:00Z', i18n.getFixedT('zh-CN')).text).toBe(
      '手机遥控暂停中，60 分钟后重试',
    );
    expect(paused('2026-11-21T11:00:00Z', i18n.getFixedT('ja')).text).toBe(
      'スマートフォン連携は一時停止中。60 分後に再試行します',
    );
  });
});

describe('phone texts', () => {
  it('shows the confirmation code in two groups and reads it digit by digit', () => {
    expect(formatCheck('482913')).toBe('482 913');
    expect(spokenCheck('482913')).toBe('4 8 2 9 1 3');
  });

  it('counts down in minutes and seconds', () => {
    expect(formatCountdown(120)).toBe('2:00');
    expect(formatCountdown(103)).toBe('1:43');
    expect(formatCountdown(9.2)).toBe('0:10');
    expect(formatCountdown(-3)).toBe('0:00');
  });

  it('puts signed out before online, and the last time seen after both', () => {
    const relative = () => '2 小時前';
    expect(phoneState(phone({ isSignedOut: true, isOnline: true }), relative, t)).toEqual({
      text: '已登出會員',
      isProblem: true,
    });
    expect(phoneState(phone({ isOnline: true }), relative, t).text).toBe('在線');
    expect(phoneState(phone(), relative, t).text).toBe('2 小時前');
  });

  it('refuses the names the daemon would, after trimming', () => {
    expect(phoneNameProblem('  ')).toBe('empty');
    expect(phoneNameProblem(' 工作手機 ')).toBeNull();
    expect(phoneNameProblem('a\nb')).toBe('control');
    expect(phoneNameProblem('a‎b')).toBe('control');
    // 22 characters of three bytes each are 66 bytes, over the 64 the daemon keeps.
    expect(phoneNameProblem('手'.repeat(21))).toBeNull();
    expect(phoneNameProblem('手'.repeat(22))).toBe('tooLong');
  });
});
