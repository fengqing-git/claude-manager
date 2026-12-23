// How a sample conversation is written down: what was said and called one after another, each with
// how long it took, and turned into the daemon's items so that the last of it ends now.
import type { ChatItem, ItemBody, ToolCategory, ToolDetail } from '@/gen/proto';

const SECOND = 1000;

/** One item of the sample and how long it took; what comes after it starts then. */
export interface Line {
  seconds: number;
  body: ItemBody;
}

export const said = (text: string): Line => ({
  seconds: 2,
  body: { kind: 'user', text, images: [], fromQueue: false },
});

export const answered = (text: string): Line => ({
  seconds: 6,
  body: { kind: 'assistant', text, isStreaming: false },
});

export const thought = (text: string, seconds = 5): Line => ({
  seconds,
  body: { kind: 'thinking', text, isStreaming: false },
});

export const ended = (durationMs: number, files: string[] = []): Line => ({
  seconds: 1,
  body: {
    kind: 'turnEnd',
    reason: 'done',
    files: files.map((path) => ({ path, added: 6, removed: 2, isCreated: false })),
    durationMs,
    tokens: { input: 2600, output: 1840, cacheRead: 61_000, cacheWrite: 1400 },
  },
});

export interface Called {
  name: string;
  input: Record<string, unknown>;
  output: string;
  seconds?: number;
  isError?: boolean;
  detail?: ToolDetail;
}

const CATEGORIES: Readonly<Record<string, ToolCategory>> = {
  Bash: 'command',
  Read: 'read',
  Edit: 'edit',
  Write: 'create',
  Grep: 'search',
  Glob: 'search',
  WebSearch: 'web',
  WebFetch: 'web',
};

let calls = 0;

export function toolBody(called: Called, state: 'running' | 'done' | 'error'): ItemBody {
  calls += 1;
  const call = `run-${calls}`;
  return {
    kind: 'tool',
    call,
    name: called.name,
    category: CATEGORIES[called.name] ?? 'other',
    group: call,
    target: '',
    state,
    isBlocked: false,
    input: called.input as never,
    ...(state === 'running' ? {} : { output: called.output }),
    ...(state === 'done' && called.detail ? { detail: called.detail } : {}),
  };
}

export const called = (tool: Called): Line => ({
  seconds: tool.seconds ?? 1,
  body: toolBody(tool, tool.isError ? 'error' : 'done'),
});

/** A command in the account's own Linux; one that fails says so in its output. */
export function ran(
  command: string,
  output: string,
  { seconds = 1, isError = false, description }: Partial<Called> & { description?: string } = {},
): Line {
  return called({
    name: 'Bash',
    input: { command, ...(description ? { description } : {}) },
    output,
    seconds,
    isError,
    detail: {
      kind: 'bash',
      stdout: output,
      stderr: '',
      isInterrupted: false,
      note: '',
      cutChars: 0,
    },
  });
}

/** A command on the computer itself, as its tools answer (`cm-hostctl`). */
export function ranOnHost(command: string, output: string, seconds: number, code = 0): Line {
  return called({
    name: 'mcp__host__run',
    input: { command },
    output: `exit code ${code} · ${seconds.toFixed(2)} s\nstdout:\n${output}`,
    seconds,
  });
}

export const read = (path: string, output: string, seconds = 0.4): Line =>
  called({ name: 'Read', input: { file_path: path }, output, seconds });

export const searched = (pattern: string, path: string, output: string): Line =>
  called({
    name: 'Grep',
    input: { pattern, path, output_mode: 'content', '-n': true },
    output,
    seconds: 0.5,
  });

export const edited = (path: string, from: string, to: string): Line =>
  called({
    name: 'Edit',
    input: { file_path: path, old_string: from, new_string: to },
    output: `The file ${path} has been updated.`,
    seconds: 0.3,
  });

export const wrote = (path: string, content: string): Line =>
  called({
    name: 'Write',
    input: { file_path: path, content },
    output: `File created successfully at: ${path}`,
    seconds: 0.3,
  });

export function lookedUp(query: string, sources: { title: string; url: string }[]): Line {
  return called({
    name: 'WebSearch',
    input: { query },
    output: sources.map(({ title, url }) => `${title}\n${url}`).join('\n\n'),
    seconds: 3,
    detail: { kind: 'sources', query, sources },
  });
}

export const fetched = (url: string, output: string, seconds = 2): Line =>
  called({
    name: 'WebFetch',
    input: { url, prompt: '这一页怎么说时区的写法？' },
    output,
    seconds,
    detail: { kind: 'fetch', url, code: 200, bytes: 48_200 },
  });

/** A tool of an MCP server: `mcp('crew', 'tasks', …)`. */
export const mcp = (
  server: string,
  tool: string,
  input: Record<string, unknown>,
  output: unknown,
  seconds = 0.6,
): Line =>
  called({
    name: `mcp__${server}__${tool}`,
    input,
    output: typeof output === 'string' ? output : JSON.stringify(output),
    seconds,
  });

/** The items of `lines`, the last of them over `now`. */
export function itemsOf(lines: readonly Line[], now: number, prefix: string): ChatItem[] {
  const total = lines.reduce((sum, line) => sum + line.seconds * SECOND, 0);
  let at = now - total;
  return lines.map(({ seconds, body }, index) => {
    const start = at;
    at += seconds * SECOND;
    const end = new Date(at).toISOString();
    const isTimed = body.kind === 'tool' || body.kind === 'thinking';
    return {
      id: `${prefix}-${index}`,
      order: index + 1,
      at: new Date(start).toISOString(),
      body: isTimed ? { ...body, endedAt: end } : body,
    };
  });
}
