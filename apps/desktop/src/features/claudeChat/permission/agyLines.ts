// What the daemon says on a card of Antigravity's (`cm-chat`'s `agy/approval.rs`), by its codes:
// who asks, what becomes of a file or a command beyond what the card shows, and how far a yes for
// the rest of the conversation goes.
import type { TFunction } from 'i18next';
import { toolLabel } from '../toolSummary';
import { text } from '../wireValues';
import { folderName } from './folderName';

/** What a person must know before they say yes. */
export const AGY_TELLING = [
  'agy_card_outside_sandbox',
  'agy_card_overwrites',
  'agy_card_daemon',
] as const;
/** What a yes for the rest of the conversation holds for. */
export const AGY_RULES = [
  'agy_card_session_command',
  'agy_card_session_edits',
  'agy_card_session_reads',
  'agy_card_session_tool',
] as const;

/** Whether they are a card's of Antigravity, whose `description` holds nothing but them. */
export const isAgyCard = (lines: readonly { code?: string }[] = []): boolean =>
  lines.some(({ code }) => code?.startsWith('agy_card_') === true);

/** Whether a subagent asks: a no ends nothing then, and what is written with it reaches nobody. */
export const isSubagents = (lines: readonly { code?: string }[] = []): boolean =>
  lines.some(({ code }) => code === 'agy_card_subagent');

/** Null for a code this version has no words for, or one without the value it needs. */
export function agyLine(
  code: string | undefined,
  params: Readonly<Record<string, unknown>>,
  t: TFunction,
): string | null {
  const always = t('agy.chat.card.forConversation');
  const folder = text(params.folder);
  switch (code) {
    case 'agy_card_outside_sandbox':
      return t('agy.chat.card.withoutLimits');
    case 'agy_card_subagent': {
      const agent = text(params.agent);
      return agent ? t('agy.chat.card.subagent', { agent }) : t('agy.chat.card.someSubagent');
    }
    case 'agy_card_overwrites':
      return t('agy.chat.card.overwrites');
    case 'agy_card_appends':
      return t('agy.chat.card.appends');
    case 'agy_card_daemon':
      return t('agy.chat.card.keepsRunning');
    case 'agy_card_session_command':
      return t('agy.chat.card.sameCommand', { always });
    case 'agy_card_session_edits':
      return folder ? t('agy.chat.card.editsBelow', { always, folder: folderName(folder) }) : null;
    case 'agy_card_session_reads':
      return folder ? t('agy.chat.card.readsBelow', { always, folder: folderName(folder) }) : null;
    case 'agy_card_session_tool': {
      const tool = text(params.tool);
      return tool ? t('agy.chat.card.sameTool', { always, tool: toolLabel(tool) }) : null;
    }
    default:
      return null;
  }
}
