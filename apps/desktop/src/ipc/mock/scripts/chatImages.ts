// What the bridge answers when the view hands it an image to paste: where it saved it, so the
// CLI can attach it by that path, or why it would not. The same checks as the bridge's own.

const IMAGE_ID = /^[0-9a-z-]{1,40}$/;
const IMAGE_TYPES: readonly string[] = ['png', 'jpg', 'jpeg', 'gif', 'webp'];
const MAX_IMAGE_BYTES = 8 * 1024 * 1024;
const BASE64 = /^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/;

interface ImageCommand {
  id?: unknown;
  ext?: unknown;
  data?: unknown;
}

function decodedSize(data: string): number {
  const padding = data.endsWith('==') ? 2 : data.endsWith('=') ? 1 : 0;
  return (data.length / 4) * 3 - padding;
}

/** The answer to an `image` command; `folder` is where this session's images go. */
export function imageAnswer(command: ImageCommand, folder: string): Record<string, unknown> {
  const id = typeof command.id === 'string' ? command.id : '';
  const ext = typeof command.ext === 'string' ? command.ext.toLowerCase() : '';
  if (!IMAGE_ID.test(id) || !IMAGE_TYPES.includes(ext)) {
    return { type: 'image_failed', id, reason: 'bad image request' };
  }
  const data = typeof command.data === 'string' ? command.data : '';
  const size = BASE64.test(data) ? decodedSize(data) : 0;
  if (size <= 0 || size > MAX_IMAGE_BYTES) {
    return { type: 'image_failed', id, reason: 'bad image size' };
  }
  return { type: 'image_saved', id, path: `${folder}/${id}.${ext}` };
}
