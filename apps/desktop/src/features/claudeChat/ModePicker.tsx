import { FilePenLine, ListTodo, ShieldAlert, ShieldCheck, Sparkles } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { Button, Menu, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { shortcutLabel } from '@/lib/platform';
import { showToast } from '@/ui/Toast';
import type { Draft } from './branch/branchActions';
import type { ChatMode } from './chatModel';
import { useChatStore } from './chatStore';
import { ChatMenuItem, ChatPopover, menuClass } from './kit/ChatMenu';
import { ChatTooltip } from './kit/ChatTooltip';
import { ConfirmDialog } from './kit/ConfirmDialog';
import { switchMode, syncMode } from './modeControl';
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
  readDraft,
}: {
  tabId: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  /** What waits in the box, carried along when full access starts the tab again. */
  readDraft: () => Draft | null;
}) {
  const { t } = useTranslation();
  const mode = useChatStore((state) => state.chats[tabId]?.mode ?? 'default');
  const [confirmsBypass, setConfirmsBypass] = useState(false);

  const apply = async (target: ChatMode) => {
    const result = await switchMode(tabId, target, readDraft());
    if (result === 'busy') showToast({ title: t('chat.mode.busy'), tone: 'warn' });
    else if (result === 'failed') showToast({ title: t('chat.mode.failed'), tone: 'warn' });
  };
  const pick = (target: ChatMode) => {
    if (target === mode) return;
    if (target === 'bypass') setConfirmsBypass(true);
    else void apply(target);
  };

  return (
    <>
      <MenuTrigger
        isOpen={isOpen}
        onOpenChange={(open) => {
          if (open) syncMode(tabId);
          onOpenChange(open);
        }}
      >
        <ChatTooltip content={t('chat.mode.label')} keys={shortcutLabel('⇧⌘M')} isDisabled={isOpen}>
          <Button
            className={styles.control}
            aria-label={t(`chat.mode.${mode}`)}
            data-danger={mode === 'bypass' || undefined}
          >
            <span className={styles.modeIcon}>{ICONS[mode]}</span>
            <span className={styles.modeLabel}>{t(`chat.mode.${mode}`)}</span>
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
