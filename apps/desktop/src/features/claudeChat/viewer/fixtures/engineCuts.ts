// What the engine makes of what the bridge said, written again here for the fixtures and the
// known differences: `limits.rs` and `translate/card.rs` of `cm-chat`, line for line.
import { toolTarget } from '../../toolSummary';
import { cutUtf8 } from '../limits';

/** `limits::one_line`: the first line, without control characters, at most 200 characters. */
function oneLine(text: string): string {
  const line = text.split(/[\n\r]/, 1)[0] ?? '';
  return Array.from(line.replace(/\p{Cc}/gu, '').trim())
    .slice(0, 200)
    .join('');
}

/** What the engine's card says of a call's input (`translate/card.rs`, `permission_ask`). */
export function cardOfInput(input: unknown) {
  const record =
    typeof input === 'object' && input !== null ? (input as Record<string, unknown>) : {};
  const description =
    typeof record.description === 'string' && record.description.trim() !== ''
      ? record.description.trim()
      : undefined;
  const cut = cutInput(record);
  return {
    kind: 'permission' as const,
    tool: '',
    subject: oneLine(toolTarget(input).short),
    ...(description === undefined ? {} : { description }),
    options: [],
    ...(() => {
      const detail = cut?.head ?? engineFullInput(record);
      return detail === null ? {} : { detail };
    })(),
    ...(cut?.isCut ? { detailTotal: cutTotal(cut) } : {}),
  };
}

/** The plugin's own bound on an input's JSON, in UTF-16 units (`channel.ts`). */
const PLUGIN_INPUT_CHARS = 32 * 1024;

/** `cut_input`: `truncated`, marked with `totalBytes`, or alone from a plugin before the mark. */
function cutInput(record: Record<string, unknown>) {
  const head = record.truncated;
  if (typeof head !== 'string') return null;
  const keys = Object.keys(record);
  if (keys.length === 2 && 'totalBytes' in record) {
    const total = record.totalBytes;
    return { head, isCut: true, total: typeof total === 'number' ? total : undefined };
  }
  if (keys.length !== 1) return null;
  return { head, isCut: head.length >= PLUGIN_INPUT_CHARS - 1, total: undefined };
}

/** `cut_total`: what the plugin said of the whole, and at least one byte more than is held. */
function cutTotal(cut: { head: string; total: number | undefined }): number {
  const held = new TextEncoder().encode(cut.head).length;
  return Math.max(cut.total ?? 0, held + 1);
}

/** `full_input`: the command or path as it is, the other fields under it. */
function engineFullInput(record: Record<string, unknown>): string | null {
  const leads = ['command', 'file_path', 'url', 'path'];
  const lead = leads.find((key) => typeof record[key] === 'string' && record[key] !== '');
  const rest = Object.entries(record)
    .filter(([key]) => key !== 'description' && key !== lead)
    .map(
      ([key, value]) =>
        `${key}: ${typeof value === 'string' ? value : JSON.stringify(value, null, 2)}`,
    )
    .join('\n');
  const parts = [lead ? String(record[lead]) : '', rest].filter((part) => part !== '');
  return parts.length > 0 ? parts.join('\n\n') : null;
}

/** `limits::head_and_tail` for a tool's output. */
export function headAndTail(text: string, max: number): string {
  if (new TextEncoder().encode(text).length <= max) return text;
  const mark = '\n…\n';
  const room = max - new TextEncoder().encode(mark).length;
  const head = cutUtf8(text, Math.floor(room / 2));
  const tailRoom = room - new TextEncoder().encode(head).length;
  const bytes = new TextEncoder().encode(text);
  let start = bytes.length - tailRoom;
  while (start < bytes.length && ((bytes[start] ?? 0) & 0xc0) === 0x80) start += 1;
  return `${head}${mark}${new TextDecoder().decode(bytes.subarray(start))}`;
}
