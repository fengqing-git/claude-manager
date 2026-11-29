import { describe, expect, it } from 'vitest';
import { applyViewerInput } from '@/features/claudeChat/viewer/chatViewer';
import { createDaemonChat } from '@/features/claudeChat/viewer/daemonState';
import { chatRef, DaemonLog, iso, START_MS } from '@/features/claudeChat/viewer/fixtures/daemonLog';
import { DESKTOP } from '@/features/claudeChat/viewer/fixtures/parity';
import type { ChatViewer } from '@/features/claudeChat/viewer/viewerTypes';
import type { ChatDesktop, QueuedMessage } from '@/gen/proto';
import { isShownEntry, isWithdrawable, leadReadinessOf } from './queueModel';

const queued = (id: string, key: string): QueuedMessage => ({
  id,
  key,
  text: id,
  images: [],
  isFailed: false,
});

function viewer(log: DaemonLog, desktop?: Partial<ChatDesktop>): ChatViewer {
  const fresh = createDaemonChat(chatRef()).viewer;
  const opened = applyViewerInput(fresh, { kind: 'opened', opened: log.opened() }).viewer;
  if (!desktop) return opened;
  return applyViewerInput(opened, { kind: 'desktop', desktop: { ...DESKTOP, ...desktop } }).viewer;
}

describe('whether 監工’s Claude Code took its conversation up', () => {
  it('knows nothing before the snapshot, or once the conversation ended', () => {
    expect(leadReadinessOf(undefined)).toBe('unknown');
    expect(leadReadinessOf(createDaemonChat(chatRef()).viewer)).toBe('unknown');
    const log = new DaemonLog();
    log.status = { state: 'finished', isLive: false, turnTokens: 0 };
    expect(leadReadinessOf(viewer(log))).toBe('unknown');
  });

  it('is starting while the daemon holds its messages and its plugin said nothing', () => {
    const log = new DaemonLog();
    log.queue = [queued('q1', 'lead-1')];
    expect(leadReadinessOf(viewer(log))).toBe('starting');
    // A frame without the plugin's version: the bridge is up, Claude Code is not yet.
    const bare = new DaemonLog();
    expect(
      leadReadinessOf(viewer(bare, { org: { usesPluginDir: true, hasSkippedPrompt: false } })),
    ).toBe('starting');
  });

  it('is ready once its plugin said hello, or a turn runs', () => {
    const log = new DaemonLog();
    log.queue = [queued('q1', 'send-1')];
    expect(leadReadinessOf(viewer(log, {}))).toBe('ready');
    const running = new DaemonLog();
    running.status = {
      state: 'replying',
      isLive: true,
      turnStartedAt: iso(START_MS),
      turnTokens: 0,
    };
    expect(leadReadinessOf(viewer(running))).toBe('ready');
    // Nothing waits and no frame came yet: nothing to say either way.
    expect(leadReadinessOf(viewer(new DaemonLog()))).toBe('unknown');
  });
});

describe('the queue as the person sees it', () => {
  it('shows the goal’s own first message and the person’s, not the daemon’s news', () => {
    expect(isShownEntry('lead-abc')).toBe(true);
    expect(isShownEntry('send-1')).toBe(true);
    expect(isShownEntry('news-abc')).toBe(false);
  });

  it('lets only the person’s own sends go back', () => {
    expect(isWithdrawable('send-1')).toBe(true);
    expect(isWithdrawable('lead-abc')).toBe(false);
    expect(isWithdrawable('news-abc')).toBe(false);
    expect(isWithdrawable(undefined)).toBe(false);
  });
});
