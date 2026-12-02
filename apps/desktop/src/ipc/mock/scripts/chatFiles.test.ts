import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { APP as CWD, type OpenedTab, openTab } from '../chats/tabTestKit';
import { createMockConnection, type MockConnection } from '../index';
import { rankFiles } from './chatFiles';

let connection: MockConnection;

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  await vi.advanceTimersByTimeAsync(0);
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

const paths = (query: string, limit = 50) => rankFiles(query, limit).map((entry) => entry.path);

/** A tab whose conversation runs, to ask its bridge. */
const opened = async () => {
  const tab = await openTab(connection);
  await vi.advanceTimersByTimeAsync(1000);
  return tab;
};

/** Asks the tab's bridge for the folder's files, through `chat.ask`; its one line of answer. */
async function listed(tab: OpenedTab, fields: object, milliseconds = 80) {
  const asked = connection.client.call('chat.ask', {
    chat: tab.chat,
    question: { type: 'list_files', ...fields } as never,
  });
  await vi.advanceTimersByTimeAsync(milliseconds);
  return (await asked).replies[0];
}

describe('the mock bridge’s file list for @', () => {
  it('ranks the fixed tree as the bridge does: rank, then depth, then length, then the path', () => {
    expect(paths('', 12)).toEqual([
      'src/',
      'docs/',
      'tests/',
      'My Notes/',
      'README.md',
      'package.json',
      'src/auth/',
      'src/auth.rs',
      'docs/setup.md',
      'src/client.rs',
      'src/session.rs',
      'tests/auth_test.rs',
    ]);
    expect(paths('')).toHaveLength(14);
    // The name starts with it (1) before the path holds it (3).
    expect(paths('au')).toEqual([
      'src/auth/',
      'src/auth.rs',
      'tests/auth_test.rs',
      'src/auth/token.rs',
    ]);
    // The path starts with it (0), shallower first.
    expect(paths('src/au')).toEqual(['src/auth/', 'src/auth.rs', 'src/auth/token.rs']);
    // Case is ignored.
    expect(paths('READ')).toEqual(['README.md']);
    // The name holds it (2) before the path does (3).
    expect(paths('otes')).toEqual(['My Notes/', 'My Notes/todo list.md']);
    // Its letters in order (4).
    expect(paths('tst')).toEqual(['tests/', 'tests/auth_test.rs', 'My Notes/todo list.md']);
    expect(paths('zzz')).toEqual([]);
  });

  it('answers after 80 ms with folders ending in a slash, the path with a space among them', async () => {
    const tab = await opened();
    let answer: unknown = null;
    void connection.client
      .call('chat.ask', {
        chat: tab.chat,
        question: { type: 'list_files', query: 'notes', root: CWD, limit: 12 },
      })
      .then((asked) => {
        answer = asked;
      });
    await vi.advanceTimersByTimeAsync(79);
    expect(answer).toBeNull();
    await vi.advanceTimersByTimeAsync(1);
    expect(answer).toEqual({
      replies: [
        {
          type: 'files',
          entries: [
            { path: 'My Notes/', isDir: true },
            { path: 'My Notes/todo list.md', isDir: false },
          ],
          isPartial: false,
        },
      ],
    });
  });

  it('gives the first `limit` rows, twelve when it is left out, and works without a root', async () => {
    const chat = await opened();
    expect(await listed(chat, { query: '', limit: 3 })).toMatchObject({
      entries: [
        { path: 'src/', isDir: true },
        { path: 'docs/', isDir: true },
        { path: 'tests/', isDir: true },
      ],
    });
    const all = (await listed(chat, { query: '' })) as { entries: unknown[] };
    expect(all.entries).toHaveLength(12);
  });

  it('fails a list whose fields are out of bounds', async () => {
    const chat = await opened();
    for (const fields of [
      { query: 'x'.repeat(201) },
      { query: 7 },
      { query: 'a', limit: 0 },
      { query: 'a', limit: 51 },
      { query: 'a', limit: 1.5 },
      { query: 'a', root: 'src' },
      { query: 'a', root: `/${'a'.repeat(4096)}` },
    ]) {
      expect(await listed(chat, fields), JSON.stringify(fields).slice(0, 80)).toEqual({
        type: 'files_failed',
      });
    }
  });

  it('fails the next list once, and cuts the next one short once, as the developer page asks', async () => {
    const chat = await opened();
    connection.scenarios.failNextFileList();
    expect(await listed(chat, { query: 'au' })).toMatchObject({ type: 'files_failed' });
    expect(await listed(chat, { query: 'au' })).toMatchObject({ type: 'files', isPartial: false });

    connection.scenarios.partialNextFileList();
    expect(await listed(chat, { query: 'au' })).toMatchObject({ type: 'files', isPartial: true });
    expect(await listed(chat, { query: 'au' })).toMatchObject({ type: 'files', isPartial: false });
  });
});
