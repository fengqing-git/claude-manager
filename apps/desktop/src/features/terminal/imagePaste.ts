import type { TerminalSession } from '@/ipc/client';
import { isWindows } from '@/lib/platform';

const MAX_BYTES = 8 * 1024 * 1024;
const MAX_TIFF_BYTES = 72 * 1024 * 1024;
const MAX_EDGE = 8192;
const MAX_PIXELS = 16 * 1024 * 1024;

interface ImagePasteOptions {
  element: HTMLElement;
  session: () => TerminalSession | null;
  enabled: () => boolean;
  pasteText: (text: string) => void;
  onError: (error: unknown) => void;
}

/** Only the focused Claude terminal handles images; ordinary text pastes pass through. */
export function imagePaste(options: ImagePasteOptions): {
  key: (event: KeyboardEvent) => boolean;
  input: (data: string) => boolean;
  invalidate: () => void;
  dispose: () => void;
} {
  const { element } = options;
  let disposed = false;
  let busy = false;
  let generation = 0;
  let keyInputPending = false;
  let keyDownCaptured = false;
  const invalidate = () => {
    generation += 1;
    keyInputPending = false;
    keyDownCaptured = false;
  };
  const current = (session: TerminalSession) =>
    !disposed &&
    options.enabled() &&
    options.session() === session &&
    element.isConnected &&
    element.contains(document.activeElement);

  const run = (session: TerminalSession, transfer: (isCurrent: () => boolean) => Promise<void>) => {
    if (busy || !current(session)) return;
    const started = generation;
    const isCurrent = () => started === generation && current(session);
    busy = true;
    void transfer(isCurrent)
      .catch((error: unknown) => {
        if (isCurrent()) options.onError(error);
      })
      .finally(() => {
        busy = false;
      });
  };

  const capture = (session: TerminalSession, fallback = '\x16') => {
    run(session, async (isCurrent) => {
      const png = await session.captureClipboardImage();
      if (!isCurrent()) return;
      if (png) await session.pasteImage(png, isCurrent);
      else session.write(fallback);
    });
  };

  const paste = (event: ClipboardEvent) => {
    const session = options.session();
    if (!session || !current(session)) return;
    const items = Array.from(event.clipboardData?.items ?? []);
    const text = event.clipboardData?.getData('text/plain') ?? '';
    const item = items.find((item) => item.kind === 'file' && item.type.startsWith('image/'));
    if (item) {
      event.preventDefault();
      event.stopImmediatePropagation();
      const file = item.getAsFile();
      run(session, async (isCurrent) => {
        if (!file || file.size > (file.type === 'image/tiff' ? MAX_TIFF_BYTES : MAX_BYTES))
          throw invalid();
        if (file.type !== 'image/png') {
          const png = await session.captureClipboardImage();
          if (!isCurrent()) return;
          if (png) {
            await session.pasteImage(png, isCurrent);
            return;
          }
          throw invalid();
        }
        const bytes = new Uint8Array(await file.arrayBuffer());
        if (!validPng(bytes)) throw invalid();
        if (isCurrent()) await session.pasteImage(bytes, isCurrent);
      });
    } else if (
      !busy &&
      (!text ||
        items.some((item) => item.kind === 'file') ||
        Array.from(event.clipboardData?.types ?? []).some(nativeImageHint) ||
        /^file:\/\//i.test(text))
    ) {
      // WKWebView may expose a screenshot as a file URL instead of an image item.
      event.preventDefault();
      event.stopImmediatePropagation();
      run(session, async (isCurrent) => {
        const png = await session.captureClipboardImage();
        if (!isCurrent()) return;
        if (png) await session.pasteImage(png, isCurrent);
        else if (text) options.pasteText(text);
      });
    }
  };
  element.addEventListener('paste', paste, true);
  element.addEventListener('focusout', invalidate);
  window.addEventListener('blur', invalidate);
  return {
    invalidate,
    key(event) {
      const session = options.session();
      const windowsPaste = isWindows() && event.altKey && !event.ctrlKey;
      const macPaste = !isWindows() && event.ctrlKey && !event.altKey;
      if (
        (windowsPaste || macPaste) &&
        ['keydown', 'keypress', 'keyup'].includes(event.type) &&
        !event.metaKey &&
        !event.shiftKey &&
        (event.code === 'KeyV' || event.key.toLowerCase() === 'v' || event.key === '\x16') &&
        session &&
        current(session)
      ) {
        event.preventDefault();
        if (event.type === 'keydown' && !event.repeat) {
          keyInputPending = true;
          keyDownCaptured = true;
          capture(session, windowsPaste ? '\x1bv' : '\x16');
        } else if (event.type === 'keypress' && !keyDownCaptured) {
          keyInputPending = true;
          keyDownCaptured = true;
          capture(session, windowsPaste ? '\x1bv' : '\x16');
        } else if (event.type === 'keyup') {
          keyInputPending = false;
          keyDownCaptured = false;
        }
        return true;
      }
      if (event.type === 'keydown') {
        keyInputPending = false;
        keyDownCaptured = false;
      }
      return false;
    },
    input(data) {
      const pasteKey = isWindows() ? '\x1bv' : '\x16';
      if (data !== pasteKey) {
        keyInputPending = false;
        return false;
      }
      const session = options.session();
      if (!session || !current(session)) return false;
      if (keyInputPending) keyInputPending = false;
      else capture(session, pasteKey);
      return true;
    },
    dispose() {
      disposed = true;
      invalidate();
      element.removeEventListener('paste', paste, true);
      element.removeEventListener('focusout', invalidate);
      window.removeEventListener('blur', invalidate);
    },
  };
}

function nativeImageHint(type: string): boolean {
  return (
    type.startsWith('image/') ||
    ['Files', 'text/uri-list', 'public.file-url', 'public.png', 'public.tiff'].includes(type)
  );
}

function validPng(bytes: Uint8Array): boolean {
  if (bytes.length < 24 || bytes.length > MAX_BYTES) return false;
  const signature = [137, 80, 78, 71, 13, 10, 26, 10];
  if (!signature.every((byte, index) => bytes[index] === byte)) return false;
  if (String.fromCharCode(...bytes.subarray(12, 16)) !== 'IHDR') return false;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const width = view.getUint32(16);
  const height = view.getUint32(20);
  return (
    width > 0 &&
    height > 0 &&
    width <= MAX_EDGE &&
    height <= MAX_EDGE &&
    width * height <= MAX_PIXELS
  );
}

function invalid() {
  return { code: 'invalid_request', message: 'paste a valid PNG up to 8 MiB and 16 megapixels' };
}
