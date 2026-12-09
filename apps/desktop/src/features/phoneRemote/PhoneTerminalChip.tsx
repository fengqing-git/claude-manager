import { Keyboard, Smartphone, SquareTerminal } from 'lucide-react';
import { Button as AriaButton, DialogTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useChatStore } from '@/features/claudeChat/chatStore';
import type { ChatHostPhone } from '@/ipc/types';
import { Popover } from '@/ui/Popover';
import { Tooltip } from '@/ui/Tooltip';
import { lastTyped, PhoneTerminalButtons, useHasJustTyped } from './PhoneTerminalActions';
import styles from './PhoneTerminalChip.module.css';
import { usePhonesAtTerminal, useTabHost } from './phonesAtTerminal';

function Glyph({ hasTyped }: { hasTyped: boolean }) {
  return hasTyped ? <Keyboard aria-hidden="true" /> : <Smartphone aria-hidden="true" />;
}

function PhoneRow({ host, phone }: { host: string; phone: ChatHostPhone }) {
  const { t } = useTranslation();
  const hasTyped = useHasJustTyped(phone.typedAt);
  const { name } = phone;
  return (
    <li className={styles.phone} data-typed={hasTyped || undefined}>
      <span className={styles.glyph}>
        <Glyph hasTyped={hasTyped} />
      </span>
      <span className={styles.what}>
        {hasTyped ? t('chat.phones.typed', { name }) : t('chat.phones.watching', { name })}
      </span>
      <span className={styles.actions}>
        <PhoneTerminalButtons host={host} phone={phone} />
      </span>
    </li>
  );
}

/**
 * In a chat tab's bar while the chat shows and phones have its terminal open: a small capsule,
 * 「「Zoe 的 iPhone」正在使用終端機」, that takes nothing from the conversation; a narrower bar
 * keeps the phone's name, or how many, and a narrow one the glyph alone. It opens a list
 * of the phones with what each does there, and a way to send each away or stop it coming back.
 * The terminal view says the same over the terminal instead (`PhoneTerminalBar`).
 */
export function PhoneTerminalChip({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const isShowingChat = useChatStore(
    (state) => state.chats[tabId]?.phase === 'active' && state.chats[tabId]?.pane === 'chat',
  );
  const host = useTabHost(tabId);
  const phones = usePhonesAtTerminal(host);
  const hasTyped = useHasJustTyped(lastTyped(phones));
  if (!isShowingChat || !host || phones.length === 0) return null;
  const [first] = phones;
  const label =
    phones.length === 1 && first
      ? t('chat.phones.chip', { name: first.name })
      : t('chat.phones.chipMany', { count: phones.length });
  return (
    <DialogTrigger>
      <Tooltip content={label}>
        <AriaButton className={styles.chip} aria-label={label} data-typed={hasTyped || undefined}>
          {/* The terminal's glyph, so the phone's name alone still says where it is. */}
          {hasTyped ? <Keyboard aria-hidden="true" /> : <SquareTerminal aria-hidden="true" />}
          <span className={styles.label} aria-hidden="true">
            {label}
          </span>
          <span className={styles.short} aria-hidden="true">
            {phones.length === 1 && first ? first.name : phones.length}
          </span>
        </AriaButton>
      </Tooltip>
      <Popover
        placement="bottom end"
        aria-label={t('chat.phones.label')}
        className={styles.popover}
      >
        <h2 className={styles.title}>{t('chat.phones.label')}</h2>
        <ul className={styles.list}>
          {phones.map((phone) => (
            <PhoneRow key={phone.phone} host={host} phone={phone} />
          ))}
        </ul>
      </Popover>
    </DialogTrigger>
  );
}
