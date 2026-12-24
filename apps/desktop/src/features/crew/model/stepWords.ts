// What a member does now, or did last, as the daemon tells it (`crew/engine/steps.rs`): the name of
// the tool it called and the one field that says the most, 「Edit .../auth/SignIn.tsx」. Here it is
// said in the words the conversation has for the same call: 「正在編輯 SignIn.tsx」.
import type { TFunction } from 'i18next';
import { toolTitle } from '@/features/claudeChat/toolActivity';
import { isQuietTool } from '@/features/claudeChat/toolSummary';

/** The field the words after a tool's name were read from. */
const FIELDS: ReadonlyMap<string, string> = new Map([
  ['Read', 'file_path'],
  ['Edit', 'file_path'],
  ['MultiEdit', 'file_path'],
  ['Write', 'file_path'],
  ['NotebookEdit', 'notebook_path'],
  ['Grep', 'pattern'],
  ['Glob', 'pattern'],
  ['WebFetch', 'url'],
  ['WebSearch', 'query'],
  ['Agent', 'description'],
]);

/** Tools whose words depend on what the daemon does not tell: whom it asks, what it does there. */
const UNTOLD = {
  mcp__task__ask: 'crew.line.working.asking',
  mcp__task__board: 'crew.line.working.board',
  mcp__task__job: 'crew.line.working.job',
} as const;

const isUntold = (tool: string): tool is keyof typeof UNTOLD => Object.hasOwn(UNTOLD, tool);

/**
 * `step` in plain words. '' for a tool the conversation keeps quiet about too; null where no tool
 * is named that is known here, as in a command: the words are then to be shown as they came.
 */
export function stepWords(step: string, t: TFunction): string | null {
  const [tool = '', ...rest] = step.split(' ');
  if (tool === '' || isQuietTool(tool)) return '';
  const detail = rest.join(' ');
  if (detail === '' && isUntold(tool)) return t(UNTOLD[tool]);
  const field = tool.startsWith('mcp__') ? 'command' : FIELDS.get(tool);
  if (field === undefined) return null;
  const input = detail === '' ? {} : { [field]: detail };
  return toolTitle({ id: tool, tool, input, state: 'running', output: '' }, true, t);
}
