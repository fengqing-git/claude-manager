// The JSON a crew tool answered with, which may carry words around it.

const MAX_SCAN_CHARS = 64 * 1024;
/** Braces tried as a start: a reply puts its object first, so a few are plenty. */
const MAX_STARTS = 16;

/** The first JSON object in a tool's text; braces inside strings don't count. */
export function firstJsonObject(text: string): Record<string, unknown> | null {
  const source = text.length > MAX_SCAN_CHARS ? text.slice(0, MAX_SCAN_CHARS) : text;
  let start = source.indexOf('{');
  for (let tries = 0; start !== -1 && tries < MAX_STARTS; tries += 1) {
    const end = matchingBrace(source, start);
    const from = start;
    start = source.indexOf('{', start + 1);
    if (end === -1) continue;
    try {
      const value: unknown = JSON.parse(source.slice(from, end + 1));
      if (typeof value === 'object' && value !== null && !Array.isArray(value)) {
        return value as Record<string, unknown>;
      }
    } catch {
      // Not JSON after all, such as `{name}` in prose: look further.
    }
  }
  return null;
}

function matchingBrace(text: string, start: number): number {
  let depth = 0;
  let inString = false;
  for (let index = start; index < text.length; index += 1) {
    const character = text[index];
    if (inString) {
      if (character === '\\') index += 1;
      else if (character === '"') inString = false;
    } else if (character === '"') {
      inString = true;
    } else if (character === '{') {
      depth += 1;
    } else if (character === '}') {
      depth -= 1;
      if (depth === 0) return index;
    }
  }
  return -1;
}

/** The object itself, or the one inside an MCP text block's `text`. */
export function answerOf(output: string): Record<string, unknown> | null {
  const found = firstJsonObject(output);
  if (found && typeof found.text === 'string' && !('id' in found) && !('error' in found)) {
    return firstJsonObject(found.text) ?? found;
  }
  return found;
}
