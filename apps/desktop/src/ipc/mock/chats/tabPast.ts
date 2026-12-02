// The past of a conversation a chat tab took up again, or forked, as `chat.items` reads it from
// Claude Code's record: a page at a time before the snapshot's `earlier`, after a moment. The
// developer page can keep the record being read, or fail the first page as an unreadable record.
import type { ChatItem, ChatItemsPage, ItemBody } from '@/gen/proto';
import { apiError, DaemonError } from '../../errors';
import type { MockRuntime } from '../runtime';

/** How the record reads: in about a second, never in the preview's time, or not the first time. */
export type MockPastReading = 'quick' | 'reading' | 'failsOnce';

export const PAST_READINGS: readonly MockPastReading[] = ['quick', 'reading', 'failsOnce'];

/** Where the newest page starts: what a taken-up conversation's snapshot names as `earlier`. */
export const NEWEST_PAGE = 'hn';
const OLDER_PAGE = 'hb.u-1';
/** How long the record takes to read: long enough to see it being read. */
const READ_MS = 1200;
const STILL_READING_MS = 10 * 60_000;

const said = (text: string): ItemBody => ({ kind: 'user', text, images: [], fromQueue: false });
const answered = (text: string): ItemBody => ({ kind: 'assistant', text, isStreaming: false });

/** A record's item: its id by kind and place, its order where its line starts. */
function recorded(at: number, kind: string, body: ItemBody): ChatItem {
  return {
    id: `${kind}-${at}`,
    order: 480_000_000 + at * 1024,
    at: new Date(Date.now() - 2 * 86_400_000 + at * 60_000).toISOString(),
    body,
  };
}

function olderItems(): ChatItem[] {
  return [
    recorded(1, 'u', said('登入後過一陣子就被登出，幫我查一下原因')),
    recorded(
      2,
      'a',
      answered('找到了：**token 到期前沒有更新**，到期後第一個請求才發現，所以被登出。'),
    ),
  ];
}

function newestItems(): ChatItem[] {
  return [
    recorded(3, 'u', said('好，直接修，順便補測試')),
    recorded(4, 'c', {
      kind: 'tool',
      call: 'h-edit',
      name: 'Edit',
      category: 'edit',
      group: 'h-edit',
      target: 'src/auth.rs',
      state: 'done',
      isBlocked: false,
      input: { file_path: '/Users/me/project/src/auth.rs' },
      output: 'Updated',
    }),
    recorded(
      5,
      'a',
      answered(
        '改好了：到期前 60 秒先更新 token，並補上兩個測試：\n\n- 快到期時會先更新\n- 更新失敗時照舊登出',
      ),
    ),
    recorded(6, 'u', said('跑一下全部的測試')),
  ];
}

export class TabPast {
  reading: MockPastReading = 'quick';
  private hasFailed = false;

  constructor(private readonly runtime: MockRuntime) {}

  /** The page before `cursor`, once the record was read. */
  async page(cursor: string): Promise<ChatItemsPage> {
    const isStuck = this.reading === 'reading';
    await this.runtime.sleep(isStuck ? STILL_READING_MS : READ_MS);
    if (this.reading === 'failsOnce' && !this.hasFailed) {
      this.hasFailed = true;
      throw new DaemonError(apiError('internal', 'the record could not be read'));
    }
    if (cursor === NEWEST_PAGE) return { items: newestItems(), earlier: OLDER_PAGE };
    if (cursor === OLDER_PAGE) return { items: olderItems() };
    throw new DaemonError(apiError('invalid_request', 'the cursor is no longer good'));
  }

  /** From now on the record reads as `reading` says; a failure comes once more. */
  set(reading: MockPastReading): void {
    this.reading = reading;
    this.hasFailed = false;
  }
}
