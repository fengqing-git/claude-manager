// The contract's bounds (crates/cm-chat-proto/src/limits.rs), which the generated types do not
// carry. `limits.test.ts` reads that file to keep the two the same.

/** Items memory keeps; cards still waiting are kept beyond it, up to `MAX_EXTRA_CARDS` more. */
export const KEPT_ITEMS = 2000;
export const MAX_EXTRA_CARDS = 100;

export const MAX_ASSISTANT_ITEM_BYTES = 64 * 1024;
export const MAX_THINKING_ITEM_BYTES = 16 * 1024;
export const MAX_USER_ITEM_BYTES = 64 * 1024;
export const MAX_PLAN_BYTES = 64 * 1024;
export const MAX_TOOL_OUTPUT_BYTES = 16 * 1024;
export const MAX_QUEUE_PREVIEW_CHARS = 2000;
export const MAX_QUESTIONS = 4;
export const MAX_PERMISSION_OPTIONS = 8;
export const MAX_IMAGES = 5;
export const MAX_PAGE_ITEMS = 200;

/** A command's output as an item holds it: four tool outputs (`events.rs`). */
export const MAX_COMMAND_BYTES = MAX_TOOL_OUTPUT_BYTES * 4;

/** Whether a queued message's text may be only its start: the queue shows no more of a long one. */
export function isQueuePreview(text: string): boolean {
  return [...text].length >= MAX_QUEUE_PREVIEW_CHARS;
}

const encoder = new TextEncoder();
const decoder = new TextDecoder();

/** The longest start of `text` of at most `max` UTF-8 bytes, never half a character. */
export function cutUtf8(text: string, max: number): string {
  // A UTF-16 unit takes at most three bytes: most texts need no counting.
  if (text.length * 3 <= max) return text;
  const bytes = encoder.encode(text);
  if (bytes.length <= max) return text;
  let end = Math.max(0, max);
  while (end > 0 && ((bytes[end] ?? 0) & 0xc0) === 0x80) end -= 1;
  return decoder.decode(bytes.subarray(0, end));
}
