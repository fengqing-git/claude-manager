export type ToolCategory =
  | 'create'
  | 'edit'
  | 'read'
  | 'command'
  | 'search'
  | 'web'
  | 'agent'
  | 'other';

/** Which phrase of a group's summary a tool counts under. */
export function toolCategory(tool: string): ToolCategory {
  switch (tool) {
    case 'Bash':
      return 'command';
    case 'Read':
      return 'read';
    case 'Write':
      return 'create';
    case 'Edit':
    case 'MultiEdit':
    case 'NotebookEdit':
      return 'edit';
    case 'Grep':
    case 'Glob':
    case 'ToolSearch':
      return 'search';
    case 'WebFetch':
    case 'WebSearch':
      return 'web';
    case 'Agent':
    case 'Task':
      return 'agent';
    default:
      return 'other';
  }
}

const READ_ONLY_TOOLS = new Set(['Read', 'Grep', 'Glob', 'WebFetch', 'WebSearch', 'ToolSearch']);

/** Calls that only look: side by side, they share one line of the conversation. */
export function isReadOnlyTool(tool: string): boolean {
  return READ_ONLY_TOOLS.has(tool);
}

const QUIET_TOOLS = new Set([
  'AskUserQuestion',
  'ExitPlanMode',
  'ToolSearch',
  'TodoWrite',
  'TaskCreate',
  'TaskUpdate',
  'TaskList',
  'TaskGet',
  'SubagentHandback',
  'StructuredOutput',
  'mcp__cm__update_plan',
  // The same tool, in sessions recorded before the plugin was renamed.
  'mcp__cm-claude-gui__update_plan',
]);

/** Tools the view answers with its own card, or that say nothing worth a row. */
export function isQuietTool(tool: string): boolean {
  return QUIET_TOOLS.has(tool);
}

export type ToolVerb =
  | 'run'
  | 'read'
  | 'edit'
  | 'write'
  | 'grep'
  | 'glob'
  | 'fetch'
  | 'search'
  | 'skill'
  | 'use';

const VERBS: Readonly<Record<string, ToolVerb>> = {
  Bash: 'run',
  Read: 'read',
  Edit: 'edit',
  MultiEdit: 'edit',
  NotebookEdit: 'edit',
  Write: 'write',
  Grep: 'grep',
  Glob: 'glob',
  WebFetch: 'fetch',
  WebSearch: 'search',
  Skill: 'skill',
};

export function toolVerb(tool: string): ToolVerb {
  return VERBS[tool] ?? 'use';
}

/** A path reads as its file name; a URL as its host. Everything else stays as it is. */
function shorten(value: string, field: string): string {
  if (field === 'url') {
    try {
      return new URL(value).host;
    } catch {
      return value;
    }
  }
  if (field === 'file_path' || field === 'notebook_path' || field === 'path') {
    return value.split('/').filter(Boolean).pop() ?? value;
  }
  return value;
}

/** What a tool call acts on, in one short line: a command, a file name, a search. */
export function toolTarget(input: unknown): { short: string; full: string } {
  if (typeof input === 'object' && input !== null) {
    const record = input as Record<string, unknown>;
    for (const field of [
      'command',
      'file_path',
      'notebook_path',
      'path',
      'pattern',
      'url',
      'query',
      'skill',
      'description',
    ]) {
      const value = record[field];
      if (typeof value === 'string' && value.length > 0) {
        const line = value.split('\n', 1)[0] ?? '';
        return { short: shorten(line, field), full: value };
      }
    }
  }
  return { short: '', full: '' };
}

/** The name people read: an MCP tool drops its `mcp__server__` prefix. */
export function toolLabel(tool: string): string {
  const match = tool.match(/^mcp__(.+?)__(.+)$/);
  return match ? `${match[1]} · ${match[2]}` : tool;
}
