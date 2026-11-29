import type { TFunction } from 'i18next';
import { toolLabel, toolVerb } from '../toolSummary';

/** The latest step in words, and what it acts on: a command or path, shown as code. */
export interface StepLine {
  label: string;
  detail: string;
  /** Words a language puts after the detail, rare but possible. */
  after: string;
  /** Code such as a command or a path; a subagent's own description is prose. */
  isCode: boolean;
}

type HostKey =
  | 'run'
  | 'jobStart'
  | 'jobRead'
  | 'jobWrite'
  | 'jobSignal'
  | 'screenshot'
  | 'click'
  | 'type'
  | 'key'
  | 'ui'
  | 'app';

/** The built-in `host` server's tools, by what they do on this computer. */
const HOST_TOOLS: Readonly<Record<string, HostKey>> = {
  run: 'run',
  job_start: 'jobStart',
  job_read: 'jobRead',
  job_write: 'jobWrite',
  job_signal: 'jobSignal',
  screenshot: 'screenshot',
  click: 'click',
  type: 'type',
  key: 'key',
};

/** Stands for the detail inside a translated phrase, so the phrase can be split around it. */
const MARK = String.fromCharCode(0x2063);

function hostKey(tool: string): HostKey | null {
  if (Object.hasOwn(HOST_TOOLS, tool)) return HOST_TOOLS[tool] ?? null;
  if (tool.startsWith('ui_')) return 'ui';
  if (tool.startsWith('app_')) return 'app';
  return null;
}

/**
 * A step as the daemon reports it, `Edit src/app.ts` or `mcp__host__run cargo test`, read like
 * the subagent steps: 正在編輯 `src/app.ts`, 在這台電腦執行 `cargo test`.
 */
export function stepLine(step: string, t: TFunction): StepLine {
  const space = step.indexOf(' ');
  const tool = space === -1 ? step : step.slice(0, space);
  const detail = space === -1 ? '' : step.slice(space + 1).trim();
  const line = (label: string, isCode = true): StepLine => ({ label, detail, after: '', isCode });
  const mcp = /^mcp__(.+?)__(.+)$/.exec(tool);
  if (mcp) {
    const key = mcp[1] === 'host' ? hostKey(mcp[2] ?? '') : null;
    return line(key ? t(`team.hostTool.${key}`) : toolLabel(tool));
  }
  if (tool === 'Agent' || tool === 'Task') return line(t('chat.tasks.kindAgent'), false);
  const verb = toolVerb(tool);
  if (verb === 'use' || !detail) return line(tool);
  const [before = '', after = ''] = t(`chat.live.${verb}`, { target: MARK }).split(MARK);
  return { label: before.trim(), detail, after: after.trim(), isCode: true };
}
