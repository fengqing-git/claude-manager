// How large each picture a tab has drawn is. Drawn again when the tab comes back, a picture takes
// its room before it has loaded, so that what is read under it stays where it was.
import { useChatStore } from '../chatStore';

export interface ImageShape {
  width: number;
  height: number;
}

/** By tab, then by the picture's address. */
const shapes = new Map<string, Map<string, ImageShape>>();

useChatStore.subscribe((state, before) => {
  if (state.chats === before.chats) return;
  for (const tabId of shapes.keys()) if (!state.chats[tabId]) shapes.delete(tabId);
});

export function noteShape(tabId: string, url: string, image: HTMLImageElement): void {
  const { naturalWidth: width, naturalHeight: height } = image;
  if (width === 0 || height === 0) return;
  const known = shapes.get(tabId) ?? new Map<string, ImageShape>();
  shapes.set(tabId, known.set(url, { width, height }));
}

export function shapeOf(tabId: string, url: string): ImageShape | undefined {
  return shapes.get(tabId)?.get(url);
}
