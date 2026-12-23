import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { patchChat, showChat } from '../chatTestKit';
import { keepPlace, keptPlace } from './readingPlace';
import { groupRows } from './rows';

const TAB = 'tab';
const said = (count: number): ChatItem[] =>
  Array.from({ length: count }, (_, at) => ({
    kind: 'user',
    id: `user-${at}`,
    text: 'Hi',
    images: [],
  }));
const PLACE = {
  item: 'user-2',
  offset: -30,
  rowLimit: 5,
  seen: 'user-5',
  answered: new Set(['plan']),
};

beforeEach(() => showChat(TAB));
afterEach(() => {
  useChatStore.setState({ chats: {} });
});

describe('where a conversation was read', () => {
  it('is kept until the conversation is left at its end', () => {
    keepPlace(TAB, PLACE);
    expect(keptPlace(TAB, groupRows(said(6)))).toEqual(PLACE);
    keepPlace(TAB, null);
    expect(keptPlace(TAB, groupRows(said(6)))).toBeNull();
  });

  it('draws the rows down from it, also those that came since', () => {
    keepPlace(TAB, PLACE);
    expect(keptPlace(TAB, groupRows(said(40)))?.rowLimit).toBe(38);
  });

  it('is forgotten with its item, its session and its tab', () => {
    keepPlace(TAB, PLACE);
    expect(keptPlace(TAB, groupRows(said(2)))).toBeNull();
    patchChat(TAB, { sessionId: 'after-clear' });
    expect(keptPlace(TAB, groupRows(said(6)))).toBeNull();
    keepPlace(TAB, PLACE);
    useChatStore.getState().remove(TAB);
    keepPlace('closed', PLACE);
    showChat(TAB, { sessionId: 'after-clear' });
    showChat('closed');
    expect(keptPlace(TAB, groupRows(said(6)))).toBeNull();
    expect(keptPlace('closed', groupRows(said(6)))).toBeNull();
  });
});
