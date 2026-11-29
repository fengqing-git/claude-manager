const MAX_SCAN_CHARS = 64 * 1024;
/** Braces tried as a start: a reply puts its object first, so a few are plenty. */
const MAX_STARTS = 16;

/**
 * The first JSON object in a tool's text, which may carry words around it. Braces inside
 * strings don't count; null when there is none or it doesn't parse.
 */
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

/** What `mcp__team__delegate` answered, as far as the card needs it. */
export interface DelegateReply {
  job: string;
  branch: string | null;
}

const JOB_ID = /^t[a-z0-9]{4}$/;

function text(value: unknown): string | null {
  return typeof value === 'string' && value.trim() ? value.trim() : null;
}

/**
 * The daemon's answer in a tool's text. Should the text be the MCP content itself, as
 * `[{"type":"text","text":"{…}"}]`, the answer is read from inside it.
 */
function answerOf(output: string): Record<string, unknown> | null {
  const found = firstJsonObject(output);
  if (found && typeof found.text === 'string' && !('job' in found) && !('error' in found)) {
    return firstJsonObject(found.text) ?? found;
  }
  return found;
}

/** What a refused team call said: the daemon answers `{"error": …}`. */
export function refusalOf(output: string): string {
  const error = text(answerOf(output)?.error);
  return error ?? output.trim();
}

/** The task a delegate call started; null until it answered, or when it was refused. */
export function parseDelegateReply(output: string): DelegateReply | null {
  const reply = answerOf(output);
  const job = text(reply?.job);
  if (!reply || !job || !JOB_ID.test(job)) return null;
  return { job, branch: text(reply.branch) };
}

/**
 * The tasks a `create_tasks` call added, in its order: `{jobs: […]}`, each an id or an object
 * that names one as `job` or `id`. Null until it answered, or when it was refused.
 */
export function parseCreatedJobs(output: string): string[] | null {
  const reply = answerOf(output);
  const jobs = reply?.jobs;
  if (!Array.isArray(jobs)) return null;
  return jobs
    .map((entry) => {
      if (typeof entry === 'string') return entry.trim();
      if (typeof entry === 'object' && entry !== null) {
        const fields = entry as Record<string, unknown>;
        return text(fields.job) ?? text(fields.id) ?? '';
      }
      return '';
    })
    .filter((id) => JOB_ID.test(id));
}
