// What an item holds only part of, fetched whole for a tab on the daemon's engine: an answer past
// 64 KiB, a tool's long output, a plan, a permission's detail (`chat.itemText`); pictures: the
// ones this window sends go up first (`chat.addImage`) and show from here, everyone else's and
// the originals come from `chat.image`; and files, written into the account's Linux before the
// message that names them (`chat.addFile`).
import type { ChatImage, ChatItem, ImageType } from '@/gen/proto';
import { toApiError } from '@/ipc/errors';
import { imageExtension, type NamedFile, type PendingImage } from '../composerFiles';
import { imageUrl } from '../kit/imageBlobs';
import { type DaemonLink, linkOf } from './daemonLink';
import { type DaemonChatState, keepText, withView } from './daemonState';
import { changeDaemonChat, daemonChatOf } from './daemonStore';
import { noteSentImage } from './viewState';

/** Longer than this is left at its start: past what the views draw well. */
const MAX_FULL_TEXT = 8 * 1024 * 1024;
/** Pages of one text fetched at most, so a daemon that keeps saying `next` cannot loop us. */
const MAX_PAGES = 64;
/** A larger file goes up in parts of at most this much each (`chat.addFile`). */
export const FILE_PART_BYTES = 4 * 1024 * 1024;

/** How much of an item is missing, and whether it may be fetched now. */
function cutOf(item: ChatItem): number | null {
  const { body } = item;
  switch (body.kind) {
    case 'user':
      return body.textTotal ?? null;
    case 'assistant':
    case 'thinking':
      return body.isStreaming ? null : (body.textTotal ?? null);
    case 'tool':
      return body.state === 'running' ? null : (body.outputTotal ?? null);
    case 'card':
      if (body.ask.kind === 'permission') return body.ask.detailTotal ?? null;
      if (body.ask.kind === 'planReview') return body.ask.planTotal ?? null;
      return null;
    default:
      return null;
  }
}

const fetching = new Map<string, Set<string>>();

async function fetchText(tabId: string, item: string, total: number): Promise<void> {
  const link = linkOf(tabId);
  if (!link) return;
  let text = '';
  let offset = 0;
  for (let page = 0; page < MAX_PAGES; page += 1) {
    const got = await link.calls.itemText({ chat: link.chat, item, offset });
    text += got.text;
    if (got.next === undefined || got.next <= offset) break;
    offset = got.next;
  }
  if (linkOf(tabId) === link)
    changeDaemonChat(tabId, (state) => keepText(state, item, { text, total }));
}

/** Fetches, one item at a time, the whole of what items hold only the start of. */
export function fillTexts(tabId: string): void {
  const state = daemonChatOf(tabId);
  if (!state || fetching.has(tabId)) return;
  const wanted = state.viewer.entries.flatMap(({ item }) => {
    const total = cutOf(item);
    const had = state.texts[item.id];
    return total !== null && total <= MAX_FULL_TEXT && had?.total !== total
      ? [{ id: item.id, total }]
      : [];
  });
  if (wanted.length === 0) return;
  const ids = new Set(wanted.map((each) => each.id));
  fetching.set(tabId, ids);
  void (async () => {
    for (const { id, total } of wanted) {
      try {
        await fetchText(tabId, id, total);
      } catch {
        // It stays cut, and says so, as before.
      }
    }
    fetching.delete(tabId);
    const now = daemonChatOf(tabId);
    if (now && now !== state && hasMore(now, ids)) fillTexts(tabId);
  })();
}

function hasMore(state: DaemonChatState, tried: ReadonlySet<string>): boolean {
  return state.viewer.entries.some(({ item }) => {
    const total = cutOf(item);
    return total !== null && !tried.has(item.id) && state.texts[item.id]?.total !== total;
  });
}

export function forgetFills(tabId: string): void {
  fetching.delete(tabId);
}

function toBase64(file: Blob): Promise<string> {
  // An empty one reads as a data URL without a comma in some engines.
  if (file.size === 0) return Promise.resolve('');
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error);
    reader.onload = () => resolve(String(reader.result).replace(/^data:[^,]*,/, ''));
    reader.readAsDataURL(file);
  });
}

function fromBase64(data: string): Uint8Array {
  const binary = atob(data);
  const bytes = new Uint8Array(binary.length);
  for (let index = 0; index < binary.length; index += 1) bytes[index] = binary.charCodeAt(index);
  return bytes;
}

/**
 * Hands the daemon this window's picture for the next `send`; resolves to its id, which shows
 * from this window's own copy from then on. Null when it was not taken.
 */
export async function addImage(tabId: string, image: PendingImage): Promise<string | null> {
  const link = linkOf(tabId);
  if (!link) return null;
  try {
    const data = await toBase64(image.file);
    const added = await link.calls.addImage({ instance: link.instance, data });
    if (added.next !== undefined) return null;
    // Of its own, which the tab lets go as it closes: the message may yet go back in the box.
    const sent = { preview: imageUrl(image.file), file: image.file, ext: image.ext };
    changeDaemonChat(tabId, (state) =>
      withView(state, (view) => noteSentImage(view, added.id, sent)),
    );
    return added.id;
  } catch {
    return null;
  }
}

/** Where a written file is in the account's Linux, or that it is not there, for want of room or not. */
export type FileAdded = { path: string } | { path: null; isDiskFull: boolean };

const NOT_ADDED: FileAdded = { path: null, isDiskFull: false };

/**
 * Writes one of this window's files into the account's Linux for the next `send`, in parts when
 * one request does not take it.
 */
export async function addFile(tabId: string, { name, file }: NamedFile): Promise<FileAdded> {
  const link = linkOf(tabId);
  if (!link) return NOT_ADDED;
  const { instance } = link;
  const total = file.size;
  try {
    if (total <= FILE_PART_BYTES) {
      const data = await toBase64(file);
      const added = await link.calls.addFile({ instance, name, data });
      return added.next === undefined && added.path ? { path: added.path } : NOT_ADDED;
    }
    let upload: string | undefined;
    let offset = 0;
    while (offset < total) {
      const data = await toBase64(file.slice(offset, offset + FILE_PART_BYTES));
      const part = { instance, name, data, offset, total };
      const added = await link.calls.addFile(upload ? { ...part, upload } : part);
      if (added.next === undefined) return added.path ? { path: added.path } : NOT_ADDED;
      // Every part moves on: one asked for again would be asked for without end.
      if (added.next <= offset) return NOT_ADDED;
      upload ??= added.id;
      offset = added.next;
    }
    return NOT_ADDED;
  } catch (error) {
    return { path: null, isDiskFull: toApiError(error).code === 'not_enough_disk' };
  }
}

/** A picture's original from the daemon; null when it could not be had. */
export async function fetchImage(tabId: string, image: string): Promise<Blob | null> {
  const link = linkOf(tabId);
  if (!link) return null;
  const parts: Uint8Array[] = [];
  let type: ImageType = 'unknown';
  let offset = 0;
  try {
    for (let page = 0; page < MAX_PAGES; page += 1) {
      const chunk = await link.calls.image({ chat: link.chat, image, offset });
      type = chunk.mediaType;
      parts.push(fromBase64(chunk.data));
      if (chunk.next === undefined || chunk.next <= offset) break;
      offset = chunk.next;
    }
  } catch {
    return null;
  }
  return type === 'unknown' ? null : new Blob(parts as BlobPart[], { type });
}

/** A picture of a message as the box takes it: this window's own copy, else the original. */
export async function pendingImageOf(
  tabId: string,
  image: ChatImage,
): Promise<PendingImage | null> {
  const own = daemonChatOf(tabId)?.view.sentImages[image.id];
  const file = own?.file ?? (await fetchImage(tabId, image.id));
  if (!file || file.size === 0) return null;
  const ext = own?.ext ?? imageExtension(file.type) ?? 'png';
  return { id: crypto.randomUUID(), ext, preview: imageUrl(file), file };
}

/** Pictures of messages from elsewhere that came without a thumbnail: their originals show. */
function fillImages(tabId: string, state: DaemonChatState): void {
  const link = linkOf(tabId);
  if (!link) return;
  const asked = requested.get(link) ?? new Set<string>();
  requested.set(link, asked);
  for (const { item } of state.viewer.entries) {
    if (item.body.kind !== 'user') continue;
    for (const image of item.body.images) {
      if (image.thumbnail || state.view.sentImages[image.id] || asked.has(image.id)) continue;
      // One the app does not take (its kind, its size) never comes.
      if (image.mediaType === 'unknown') continue;
      asked.add(image.id);
      fetchOriginal(link, image, asked);
    }
  }
}

/** The originals each tab asked for: a conversation opened again has a link, and asks, of its own. */
const requested = new WeakMap<DaemonLink, Set<string>>();
/** Waits before an original that did not come is asked for again (an account still starting). */
const IMAGE_RETRY_MS: readonly number[] = [2_000, 10_000, 60_000];

function fetchOriginal(link: DaemonLink, image: ChatImage, asked: Set<string>, tries = 0): void {
  const { tabId } = link;
  if (linkOf(tabId) !== link) return;
  void fetchImage(tabId, image.id).then((file) => {
    // The tab let go meanwhile: nothing would release a preview made now.
    if (linkOf(tabId) !== link) return;
    if (!file) {
      const wait = IMAGE_RETRY_MS[tries];
      // From here on the next event may ask anew.
      if (wait === undefined) asked.delete(image.id);
      else setTimeout(() => fetchOriginal(link, image, asked, tries + 1), wait);
      return;
    }
    const ext = imageExtension(file.type) ?? 'png';
    const shown = { preview: imageUrl(file), file, ext };
    changeDaemonChat(tabId, (now) => withView(now, (view) => noteSentImage(view, image.id, shown)));
  });
}

/** What the tab's items hold only part of, fetched once the viewer changed. */
export function fillContent(tabId: string): void {
  const state = daemonChatOf(tabId);
  if (!state) return;
  fillTexts(tabId);
  fillImages(tabId, state);
}
