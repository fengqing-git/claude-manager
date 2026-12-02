// Pictures of waiting messages, kept on the tab's chat host (`chatHost.putImage`) so that a later
// launch of the app can send them. The record names them by the host's ids; what no waiting
// message holds any more is dropped from the host.
import type { DaemonClient } from '@/ipc/client';
import { imageExtension, MAX_IMAGE_BYTES, type PendingImage } from '../composerFiles';
import { imageUrl } from '../kit/imageBlobs';

export type ImageClient = Pick<DaemonClient, 'call'>;

const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/;

interface TabImages {
  host: string;
  /** By the picture's own id: the host's id, null while it goes up, or `lost` if it could not. */
  kept: Map<string, string | null | 'lost'>;
}

const tabs = new Map<string, TabImages>();

function tabImages(tabId: string, host: string): TabImages {
  const known = tabs.get(tabId);
  if (known?.host === host) return known;
  const fresh: TabImages = { host, kept: new Map() };
  tabs.set(tabId, fresh);
  return fresh;
}

/** Takes off the host what no waiting message holds any more. */
export function dropUnheld(tabId: string, client: ImageClient, held: ReadonlySet<string>): void {
  const own = tabs.get(tabId);
  if (!own) return;
  for (const [imageId, kept] of own.kept) {
    if (held.has(imageId) || kept === null) continue;
    own.kept.delete(imageId);
    if (kept !== 'lost') {
      void client.call('chatHost.dropImage', { host: own.host, image: kept }).catch(() => {});
    }
  }
}

/** Notes a picture a later launch put back from the host: it is kept there already. */
export function noteKept(tabId: string, host: string, imageId: string, hostImage: string): void {
  tabImages(tabId, host).kept.set(imageId, hostImage);
}

/** A picture the host keeps, as a waiting message holds it; null when it can't be had. */
export async function fetchImage(
  client: ImageClient,
  host: string,
  image: string,
): Promise<PendingImage | null> {
  try {
    const answer = await client.call('chatHost.image', { host, image });
    const ext = imageExtension(answer.mediaType);
    if (!ext || !BASE64.test(answer.data) || (answer.data.length * 3) / 4 > MAX_IMAGE_BYTES + 3) {
      return null;
    }
    const raw = atob(answer.data);
    const bytes = new Uint8Array(raw.length);
    for (let index = 0; index < raw.length; index += 1) bytes[index] = raw.charCodeAt(index);
    const file = new Blob([bytes], { type: answer.mediaType });
    return { id: crypto.randomUUID(), ext, preview: imageUrl(file), file };
  } catch {
    return null;
  }
}

/** The tab closed, or its host changed: nothing more is kept for it here. */
export function forgetImages(tabId: string): void {
  tabs.delete(tabId);
}
