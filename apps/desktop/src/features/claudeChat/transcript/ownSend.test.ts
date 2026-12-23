import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '../chatStore';
import { noteRecordChange } from '../hosting/recordSignals';
import { createDaemonChat } from '../viewer/daemonState';
import { putDaemonChat } from '../viewer/daemonStore';
import { onOwnAnswer, onOwnSend } from './ownSend';

const TAB = 'tab';

afterEach(() => {
  useChatStore.setState({ chats: {}, viewers: {} });
});

describe('a message sent from this window', () => {
  it('is heard once it went, for its own tab', () => {
    const onSent = vi.fn();
    const stop = onOwnSend(TAB, onSent);
    noteRecordChange(TAB);
    noteRecordChange('other', true);
    expect(onSent).not.toHaveBeenCalled();
    noteRecordChange(TAB, true);
    expect(onSent).toHaveBeenCalledTimes(1);
    stop();
    noteRecordChange(TAB, true);
    expect(onSent).toHaveBeenCalledTimes(1);
  });

  it('is not a card answered here, and is heard again after one', async () => {
    putDaemonChat(TAB, createDaemonChat({ instance: 'account', session: 'session' }));
    const onSent = vi.fn();
    const stop = onOwnSend(TAB, onSent);
    useChatStore.getState().setRequest(TAB, 'card', 'allowed');
    noteRecordChange(TAB, true);
    expect(onSent).not.toHaveBeenCalled();
    await Promise.resolve();
    noteRecordChange(TAB, true);
    expect(onSent).toHaveBeenCalledTimes(1);
    stop();
  });
});

describe('a card answered in this window', () => {
  it('is told by its item, for its own tab', () => {
    for (const tab of [TAB, 'other']) {
      putDaemonChat(tab, createDaemonChat({ instance: 'account', session: tab }));
    }
    const onAnswer = vi.fn();
    const stop = onOwnAnswer(TAB, onAnswer);
    useChatStore.getState().setRequest(TAB, 'plan', 'allowed');
    useChatStore.getState().setRequest('other', 'theirs', 'allowed');
    useChatStore.getState().setRequest(TAB, 'question', 'denied');
    useChatStore.getState().dismissSuggestion(TAB);
    expect(onAnswer.mock.calls).toEqual([['plan'], ['question']]);
    stop();
    useChatStore.getState().setRequest(TAB, 'later', 'allowed');
    expect(onAnswer).toHaveBeenCalledTimes(2);
  });
});
