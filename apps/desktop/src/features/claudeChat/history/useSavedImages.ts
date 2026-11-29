import { useEffect, useMemo, useState } from 'react';
import type { SavedImages } from '../chatModel';
import { send } from '../chatRoute';
import { imageBlob, imageUrl, releaseImage } from '../kit/imageBlobs';
import { beginImageRequest } from './historyStore';

// Images of a saved session stay in Linux until a row that shows them is on screen. They come one
// at a time, and the most recent few stay around so going back and forth doesn't read them again.

const MAX_KEPT = 48;

const kept = new Map<string, string>();
const loading = new Map<string, Promise<string | null>>();
const queues = new Map<string, Promise<unknown>>();

function keep(key: string, url: string): void {
  kept.set(key, url);
  const oldest = kept.size > MAX_KEPT ? kept.keys().next().value : undefined;
  if (oldest !== undefined) {
    const old = kept.get(oldest);
    if (old) releaseImage(old);
    kept.delete(oldest);
  }
}

function fetchImage(tabId: string, saved: SavedImages, index: number): Promise<string | null> {
  return new Promise((resolve) => {
    const requestId = beginImageRequest(tabId, (blob) => {
      resolve(blob ? imageUrl(blob) : null);
    });
    send(tabId, {
      type: 'read_image',
      requestId,
      id: saved.session,
      ref: saved.ref,
      index,
    });
  });
}

function loadImage(tabId: string, saved: SavedImages, index: number): Promise<string | null> {
  const key = `${saved.session}/${saved.ref}/${index}`;
  const known = kept.get(key);
  if (known) return Promise.resolve(known);
  const running = loading.get(key);
  if (running) return running;
  const queue = queues.get(tabId) ?? Promise.resolve();
  const load = queue.then(() => fetchImage(tabId, saved, index));
  queues.set(
    tabId,
    load.catch(() => null),
  );
  const done = load.then((url) => {
    loading.delete(key);
    if (url) keep(key, url);
    return url;
  });
  loading.set(key, done);
  return done;
}

/** One image of a saved message, as its bytes. */
export async function savedImage(
  tabId: string,
  saved: SavedImages,
  index: number,
): Promise<Blob | null> {
  const url = await loadImage(tabId, saved, index);
  return url ? imageBlob(url) : null;
}

export type ImageSlot =
  | { key: string; state: 'loading' }
  | { key: string; state: 'ready'; url: string }
  | { key: string; state: 'failed'; retry: () => void };

/** Each saved image of a message as it comes in. */
export function useSavedImages(
  tabId: string,
  saved: SavedImages | undefined,
): readonly ImageSlot[] {
  const [urls, setUrls] = useState<Readonly<Record<number, string | null>>>({});
  const [attempt, setAttempt] = useState(0);
  const count = saved?.count ?? 0;

  // biome-ignore lint/correctness/useExhaustiveDependencies: a retry is a reason to look again.
  useEffect(() => {
    if (!saved) return;
    let isCurrent = true;
    for (let index = 0; index < saved.count; index += 1) {
      void loadImage(tabId, saved, index).then((url) => {
        if (isCurrent) setUrls((current) => ({ ...current, [index]: url }));
      });
    }
    return () => {
      isCurrent = false;
    };
  }, [tabId, saved?.session, saved?.ref, saved?.count, attempt]);

  return useMemo(
    () =>
      Array.from({ length: count }, (_, index): ImageSlot => {
        const key = `saved-${index}`;
        const url = urls[index];
        if (url) return { key, state: 'ready', url };
        if (url === null) {
          return {
            key,
            state: 'failed',
            retry: () => {
              setUrls((current) => {
                const { [index]: _dropped, ...rest } = current;
                return rest;
              });
              setAttempt((value) => value + 1);
            },
          };
        }
        return { key, state: 'loading' };
      }),
    [count, urls],
  );
}
