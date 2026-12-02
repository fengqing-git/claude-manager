import { FilePenLine, ListTodo, ShieldAlert, ShieldCheck, Sparkles } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { Button, Menu, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { shortcutLabel } from '@/lib/platform';
import { Spinner } from '@/ui/Spinner';
import { showToast } from '@/ui/Toast';
import type { ChatMode } from './chatModel';
import { useChatStore } from './chatStore';
import { ChatMenuItem, ChatPopover, menuClass } from './kit/ChatMenu';
import { ChatTooltip } from './kit/ChatTooltip';
import { ConfirmDialog } from './kit/ConfirmDialog';
import { switchMode } from './modeControl';
import styles from './PromptFooter.module.css';

const ORDER: readonly ChatMode[] = ['default', 'acceptEdits', 'plan', 'auto', 'bypass'];
const GLYPH = { size: 15, strokeWidth: 1.75, 'aria-hidden': true } as const;
const ICONS: Record<ChatMode, ReactNode> = {
  default: <ShieldCheck {...GLYPH} />,
  acceptEdits: <FilePenLine {...GLYPH} />,
  plan: <ListTodo {...GLYPH} />,
  auto: <Sparkles {...GLYPH} />,
  bypass: <ShieldAlert {...GLYPH} />,
};
/** Shift+Tab walks the modes the way it does in the terminal; bypass is never one key away. */
const CYCLE: readonly ChatMode[] = ['default', 'acceptEdits', 'plan', 'auto'];

export function nextMode(mode: ChatMode): ChatMode {
  const at = CYCLE.indexOf(mode);
  return CYCLE[(at + 1) % CYCLE.length] ?? 'default';
}

/** The permission mode of this tab, as Shift+Tab sets it in the terminal; its name alone in the row. */
export function ModePicker({
  tabId,
  isOpen,
  onOpenChange,
}: {
  tabId: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}) {
  const { t } = useTranslation();
  const mode = useChatStore((state) => state.chats[tabId]?.mode ?? 'default');
  // Into or out of full access a new `claude` starts: the picker waits for it.
  const switching = useChatStore((state) => state.chats[tabId]?.switchingMode ?? null);
  const shown = switching ?? mode;
  const label = switching
    ? t('chat.mode.switching', { mode: t(`chat.mode.${switching}`) })
    : t(`chat.mode.${mode}`);
  const [confirmsBypass, setConfirmsBypass] = useState(false);

  const apply = async (target: ChatMode) => {
    const result = await switchMode(tabId, target);
    if (result === 'busy') showToast({ title: t('chat.mode.busy'), tone: 'warn' });
    else if (result === 'switching') {
      showToast({ title: t('chat.mode.stillSwitching'), tone: 'warn' });
    } else if (result === 'failed' && target !== 'bypass' && mode !== 'bypass') {
      // A relaunch that failed says so in the conversation itself.
      showToast({ title: t('chat.mode.failed'), tone: 'warn' });
    }
  };
  const pick = (target: ChatMode) => {
    if (target === mode) return;
    if (target === 'bypass') setConfirmsBypass(true);
    else void apply(target);
  };

  return (
    <>
      <MenuTrigger isOpen={isOpen} onOpenChange={onOpenChange}>
        <ChatTooltip content={t('chat.mode.label')} keys={shortcutLabel('⇧⌘M')} isDisabled={isOpen}>
          <Button
            className={styles.control}
            aria-label={label}
            aria-busy={switching !== null || undefined}
            isDisabled={switching !== null}
            data-danger={shown === 'bypass' || undefined}
            data-switching={switching !== null || undefined}
          >
            <span className={styles.modeIcon}>
              {switching ? <Spinner size="small" /> : ICONS[mode]}
            </span>
            <span className={styles.modeLabel}>{label}</span>
          </Button>
        </ChatTooltip>
        <ChatPopover placement="top end" offset={4} width={280}>
          <Menu
            aria-label={t('chat.mode.label')}
            className={menuClass}
            selectionMode="single"
            disallowEmptySelection
            selectedKeys={[mode]}
            onAction={(key) => pick(String(key) as ChatMode)}
          >
            {ORDER.map((item) => (
              <ChatMenuItem
                key={item}
                id={item}
                label={t(`chat.mode.${item}`)}
                description={t(`chat.mode.${item}Detail`)}
              />
            ))}
          </Menu>
        </ChatPopover>
      </MenuTrigger>
      <ConfirmDialog
        isOpen={confirmsBypass}
        title={t('chat.mode.bypassTitle')}
        body={t('chat.mode.bypassBody')}
        confirmLabel={t('chat.mode.bypassConfirm')}
        isDanger
        onOpenChange={setConfirmsBypass}
        onConfirm={() => void apply('bypass')}
      />
    </>
  );
}
