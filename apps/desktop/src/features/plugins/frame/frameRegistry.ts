import { readConnect } from './protocol';

// One listener on the app's window for every plugin frame. A message counts only when its source
// is exactly a frame the app made (not a frame inside it, not another window) and it asks to
// connect; anything else is left alone, without an answer.

export interface RegisteredFrame {
  /** The frame's window now; null while the frame isn't in the document. */
  window: () => Window | null;
  connect: (source: Window, bridge: number) => void;
}

const frames = new Set<RegisteredFrame>();

function onMessage(event: MessageEvent): void {
  const { source } = event;
  if (source === null) return;
  for (const frame of frames) {
    if (frame.window() !== source) continue;
    const bridge = readConnect(event.data);
    if (bridge !== null) frame.connect(source as Window, bridge);
    return;
  }
}

export function registerFrame(frame: RegisteredFrame): () => void {
  if (frames.size === 0) window.addEventListener('message', onMessage);
  frames.add(frame);
  return () => {
    frames.delete(frame);
    if (frames.size === 0) window.removeEventListener('message', onMessage);
  };
}
