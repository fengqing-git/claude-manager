// Calls and messages of the collaboration before crews (the `team` tools), in conversations kept
// from then: named in plain words, and nothing more. Their tasks are gone.
import type { TFunction } from 'i18next';
import { tightenPunctuation } from '@/lib/quotes';
import type { ToolChild } from '../chatModel';

const PREFIX = /^mcp__(?:team|plugin_cm-desktop_team)__(.+)$/;

export function pastTeamTool(tool: string): string | null {
  return PREFIX.exec(tool)?.[1] ?? null;
}

const MAX_TEXT = 200;

function text(value: unknown): string {
  return typeof value === 'string' ? value.trim().slice(0, MAX_TEXT) : '';
}

function fieldsOf(input: unknown): Record<string, unknown> {
  return typeof input === 'object' && input !== null && !Array.isArray(input)
    ? (input as Record<string, unknown>)
    : {};
}

/** 「把「登入頁」交給 Lucky」; 「安排了協作」 for calls whose point is gone with their tasks. */
export function pastTeamTitle(item: ToolChild, t: TFunction): string {
  const fields = fieldsOf(item.input);
  switch (pastTeamTool(item.tool)) {
    case 'delegate': {
      const title = text(fields.title);
      const helper = text(fields.account) || text(fields.agent);
      if (!title || !helper) break;
      return tightenPunctuation(t('crew.past.delegate', { title, helper }));
    }
    case 'create_tasks':
      return t('crew.past.create', {
        count: Array.isArray(fields.tasks) ? fields.tasks.length : 0,
      });
    case 'wait':
      return t('crew.past.wait');
    case 'helpers':
      return t('crew.call.done.members');
    case 'list_tasks':
    case 'get_task':
    case 'history':
      return t('crew.call.done.tasks');
  }
  return t('crew.call.done.unknown');
}
