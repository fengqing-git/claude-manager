import { Lock } from 'lucide-react';
import { Focusable } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import { useChatStore } from './chatStore';
import { ChatTooltip } from './kit/ChatTooltip';
import { ICON_XS } from './kit/icons';
import { isEffort, type ModelChoice, mainModels, modelLabel } from './modelCatalog';
import styles from './PromptFooter.module.css';

const NO_OPTIONS: readonly string[] = [];
const NO_CHOICES: readonly ModelChoice[] = [];

/**
 * In place of the model and mode pickers, for a conversation a plugin opened: it keeps the model,
 * effort and permission mode it started with, whoever takes it up (`plugin_chats.rs`). They show
 * as they are, and say why they cannot be changed.
 */
export function FixedControls({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const model = useChatStore((state) => state.chats[tabId]?.model ?? null);
  const effort = useChatStore((state) => state.chats[tabId]?.effort ?? null);
  const mode = useChatStore((state) => state.chats[tabId]?.mode ?? 'default');
  const options = useChatStore((state) => state.chats[tabId]?.modelOptions ?? NO_OPTIONS);
  const choices = useChatStore((state) => state.chats[tabId]?.modelChoices ?? NO_CHOICES);
  const modelName = modelLabel(model, mainModels(choices, options));
  const effortName = isEffort(effort) ? t(`chat.effort.${effort}`) : null;
  const modeName = t(`chat.mode.${mode}`);
  const why = t('chat.plugin.fixed');
  return (
    <>
      {modelName && (
        <ChatTooltip content={t('chat.model.label')} description={why}>
          <Focusable>
            <span
              role="img"
              className={classNames(styles.control, styles.model)}
              data-fixed=""
              aria-label={t('chat.plugin.model', {
                model: [modelName, effortName].filter(Boolean).join(' '),
              })}
            >
              <span className={styles.modelName}>{modelName}</span>
              {effortName && <span className={styles.modelEffort}>{effortName}</span>}
            </span>
          </Focusable>
        </ChatTooltip>
      )}
      <ChatTooltip content={t('chat.mode.label')} description={why}>
        <Focusable>
          <span
            role="img"
            className={styles.control}
            data-fixed=""
            aria-label={t('chat.plugin.mode', { mode: modeName })}
          >
            <Lock {...ICON_XS} className={styles.glyph} />
            <span className={styles.modeLabel}>{modeName}</span>
          </span>
        </Focusable>
      </ChatTooltip>
    </>
  );
}
