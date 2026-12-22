import type { TFunction } from 'i18next';
import type { ToolChild, ToolItem } from './chatModel';
import { crewToolOf } from './crew/crewTools';
import { crewStepTitle } from './crew/crewWords';
import { pastTeamTitle, pastTeamTool } from './crew/pastTeam';
import { type DiffLine, type DiffStats, diffStats, lineDiff } from './lineDiff';
import {
  type ToolCategory,
  type ToolVerb,
  toolCategory,
  toolLabel,
  toolTarget,
  toolVerb,
} from './toolSummary';
import { hasFailedOnHost } from './tools/hostCommand';

const MAX_PHRASES = 3;
const MAX_PARAM_CHARS = 2000;

function record(input: unknown): Record<string, unknown> {
  return typeof input === 'object' && input !== null && !Array.isArray(input)
    ? (input as Record<string, unknown>)
    : {};
}

function description(input: unknown): string | null {
  const value = record(input).description;
  return typeof value === 'string' && value.trim() ? value.trim() : null;
}

function fileName(input: unknown): string | null {
  const { file_path: file, notebook_path: notebook } = record(input);
  const path = [file, notebook].find((value) => typeof value === 'string' && value);
  return typeof path === 'string' ? (path.split(/[\\/]/).filter(Boolean).pop() ?? null) : null;
}

/** A call the worktree's isolation refused: an explanation in the view, not a failure. */
export function isRefused(item: ToolChild): boolean {
  return item.blocked === 'worktree';
}

/** Nothing in the group got through: its line says why, not what the calls would have done. */
export function isAllRefused(tools: readonly ToolChild[]): boolean {
  return tools.length > 0 && tools.every(isRefused);
}

/**
 * A call that ended in an error or that the person refused, or whose command failed on the
 * computer; not one the worktree refused.
 */
export function isFailed(item: ToolChild): boolean {
  return (item.state === 'error' && !isRefused(item)) || hasFailedOnHost(item);
}

/** Calls that did nothing when they failed: no file was created, edited or read. */
function isUndoneWhenFailed(verb: ToolVerb): verb is 'write' | 'edit' | 'read' {
  return verb === 'write' || verb === 'edit' || verb === 'read';
}

/** One call in a line: the command's own description, or 讀取了 zoom.png. Live is what runs now. */
export function toolTitle(item: ToolChild, isLive: boolean, t: TFunction): string {
  if (crewToolOf(item.tool)) return crewStepTitle(item, isLive, t);
  if (pastTeamTool(item.tool)) return pastTeamTitle(item, t);
  // Finished, these two are a row of the conversation; only a running one has a line to name.
  if (isLive && item.tool === 'EnterWorktree') return t('chat.worktree.row.entering');
  if (isLive && item.tool === 'ExitWorktree') return t('chat.worktree.row.leaving');
  const own = description(item.input);
  if (own && (item.tool === 'Bash' || item.tool === 'Agent' || item.tool === 'Task')) return own;
  const verb = toolVerb(item.tool);
  const target = toolTarget(item.input).short;
  if (verb === 'use' || !target) {
    return t(isLive ? 'chat.live.use' : 'chat.done.use', { name: toolLabel(item.tool) });
  }
  if (isLive) return t(`chat.live.${verb}`, { target });
  if (isFailed(item) && isUndoneWhenFailed(verb)) return t(`chat.notDone.${verb}`, { target });
  return t(`chat.done.${verb}`, { target });
}

const NAMED: Partial<Record<ToolCategory, 'create' | 'edit' | 'read'>> = {
  create: 'create',
  edit: 'edit',
  read: 'read',
};

function phrase(category: ToolCategory, tools: readonly ToolChild[], t: TFunction): string {
  const only = tools.length === 1 ? tools[0] : undefined;
  const named = only && NAMED[category];
  const name = named && fileName(only.input);
  if (named && name) {
    return t(isFailed(only) ? `chat.tools.${named}NamedFailed` : `chat.tools.${named}Named`, {
      name,
    });
  }
  return t(`chat.tools.${category}`, { count: tools.length });
}

/**
 * 建立了 1 個檔案、執行了 3 個指令，以及其他 6 個動作（1 個失敗）. A single call uses its own line.
 * What the worktree's isolation refused was not done, and did not fail: the line tells the rest.
 */
export function summarizeTools(all: readonly ToolItem[], t: TFunction): string {
  if (isAllRefused(all)) return t('chat.worktree.row.blocked');
  const tools = all.filter((tool) => !isRefused(tool));
  const failed = tools.filter(isFailed).length;
  let text: string;
  if (tools.length === 1 && tools[0]) {
    text = toolTitle(tools[0], false, t);
  } else {
    const byCategory = new Map<ToolCategory, ToolChild[]>();
    for (const tool of tools) {
      const category = toolCategory(tool.tool);
      byCategory.set(category, [...(byCategory.get(category) ?? []), tool]);
    }
    const entries = [...byCategory.entries()];
    const rest = entries.slice(MAX_PHRASES).reduce((sum, [, group]) => sum + group.length, 0);
    text = entries
      .slice(0, MAX_PHRASES)
      .map(([category, group]) => phrase(category, group, t))
      .join(t('chat.tools.join'));
    if (rest > 0) text += t('chat.tools.more', { count: rest });
    text = `${text.charAt(0).toUpperCase()}${text.slice(1)}`;
  }
  return failed > 0 ? `${text}${t('chat.tools.failed', { count: failed })}` : text;
}

export interface InputDiff {
  path: string | null;
  lines: readonly DiffLine[];
  stats: DiffStats;
}

/** The change an edit or a new file makes, read from what the tool was asked to do. */
export function inputDiff(tool: string, input: unknown): InputDiff | null {
  const { file_path: file, old_string: before, new_string: after, content, edits } = record(input);
  const path = typeof file === 'string' ? file : null;
  let lines: DiffLine[] | null = null;
  if (tool === 'Edit' && typeof before === 'string' && typeof after === 'string') {
    lines = lineDiff(before, after);
  } else if (tool === 'MultiEdit' && Array.isArray(edits)) {
    lines = edits.flatMap((edit) => {
      const { old_string: from, new_string: to } = record(edit);
      return typeof from === 'string' && typeof to === 'string' ? lineDiff(from, to) : [];
    });
  } else if (tool === 'Write' && typeof content === 'string') {
    lines = lineDiff('', content);
  }
  return lines && { path, lines, stats: diffStats(lines) };
}

/** All a group's edits together; null when it changed no file. A refused edit changed nothing. */
export function groupDiffStats(tools: readonly ToolChild[]): DiffStats | null {
  const diffs = tools.flatMap((tool) =>
    isRefused(tool) ? [] : (inputDiff(tool.tool, tool.input) ?? []),
  );
  if (diffs.length === 0) return null;
  return {
    added: diffs.reduce((sum, diff) => sum + diff.stats.added, 0),
    removed: diffs.reduce((sum, diff) => sum + diff.stats.removed, 0),
  };
}

export interface ParamRow {
  key: string;
  value: string;
  isProse: boolean;
}

function looksLikeProse(value: string): boolean {
  return /\s/.test(value.trim()) && !/[{}();=|<>$]|^[./~]/.test(value);
}

export function paramRows(input: unknown): readonly ParamRow[] {
  return Object.entries(record(input)).map(([key, value]) => {
    const text = typeof value === 'string' ? value : (JSON.stringify(value) ?? String(value));
    return {
      key,
      value: text.length > MAX_PARAM_CHARS ? `${text.slice(0, MAX_PARAM_CHARS)}…` : text,
      isProse: typeof value === 'string' && looksLikeProse(value),
    };
  });
}

/**
 * What a permission card shows when there is no change to draw, whole: the plugin already bounds
 * the input, and the card's box scrolls.
 */
export function permissionDetail(input: unknown): string | null {
  const { command, file_path: file, url, path } = record(input);
  for (const value of [command, file, url, path]) {
    if (typeof value === 'string' && value) return value;
  }
  if (input === undefined || input === null) return null;
  return JSON.stringify(input, null, 2) ?? null;
}
