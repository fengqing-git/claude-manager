// What Antigravity's engine tells in a conversation by codes of its own (`cm-chat`'s `agy/`).
import type { TFunction } from 'i18next';
import type { ChatItem } from '../chatModel';

type Notice = Extract<ChatItem, { kind: 'notice' }>;

/** Such a notice in the person's language, with the agent's `name`; null for any other. */
export function agyNoticeWords({ code }: Notice, name: string, t: TFunction): string | null {
  switch (code) {
    case 'turn_stopped_by_denial':
      return t('agy.chat.denial.stopped');
    case 'agy_question_declined':
      return t('agy.chat.notice.questionSkipped', { name });
    case 'agy_plugin_off':
      return t('agy.chat.notice.pluginOff', { mode: t('chat.mode.plan') });
    case 'agy_plugin_unsure':
      return t('agy.chat.notice.pluginUnsure', { mode: t('chat.mode.plan') });
    case 'agy_written_beside':
      return t('agy.chat.notice.writtenBeside');
    default:
      return null;
  }
}
