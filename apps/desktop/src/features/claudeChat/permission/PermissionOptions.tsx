import type { TFunction } from 'i18next';
import { ChevronDown } from 'lucide-react';
import { useMemo } from 'react';
import { Menu, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { answerWithOption } from '../bridgeSession';
import type { ChatItem } from '../chatModel';
import { ChatButton } from '../kit/ChatButton';
import { ChatMenuItem, ChatPopover, menuClass } from '../kit/ChatMenu';
import { ChatTooltip } from '../kit/ChatTooltip';
import { ICON_XS } from '../kit/icons';
import styles from './PermissionOptions.module.css';
import { offeredOptions, type PermissionOption } from './suggestions';

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

const SHOWN_SUBJECTS = 3;
/** `Tool(content)`: one use of a tool. A bare name is every use of it. */
const ONE_USE = /^[^()]+\(.*\)$/s;
const MODE_NAMES = ['default', 'acceptEdits', 'plan', 'auto'] as const;

function subjectOf(option: PermissionOption, subject: string, t: TFunction): string {
  if (option.kind !== 'rule' || ONE_USE.test(subject)) return subject;
  return t('chat.permission.wholeTool', { tool: subject });
}

function subjectsOf(option: PermissionOption, t: TFunction): string {
  const shown = option.subjects
    .slice(0, SHOWN_SUBJECTS)
    .map((subject) => subjectOf(option, subject, t));
  const list = shown.join(t('chat.permission.subjectSeparator'));
  return option.subjects.length > SHOWN_SUBJECTS ? `${list}…` : list;
}

/** What choosing the option does, in the words the conversation keeps afterwards. */
export function optionLabel(option: PermissionOption, t: TFunction): string {
  if (option.kind === 'mode') {
    const mode = MODE_NAMES.find((name) => name === option.subjects[0]);
    return t('chat.permission.option.mode', {
      mode: mode ? t(`chat.mode.${mode}`) : (option.subjects[0] ?? ''),
    });
  }
  const subject = subjectsOf(option, t);
  if (option.kind === 'directory') return t('chat.permission.option.directory', { subject });
  return t(`chat.permission.option.${option.scope}`, { subject });
}

/** How long it lasts, or which file keeps it. */
export function optionDetail(option: PermissionOption, t: TFunction): string {
  return option.file
    ? t('chat.permission.savedTo', { file: option.file })
    : t('chat.permission.sessionOnly');
}

/**
 * The CLI's own ways to stop asking, each offered only when it can be said exactly what it does:
 * one is a button, several are a menu.
 */
export function PermissionOptions({ tabId, item }: { tabId: string; item: RequestItem }) {
  const { t } = useTranslation();
  const options = useMemo(() => offeredOptions(item.suggestions), [item.suggestions]);
  const choose = (option: PermissionOption) =>
    answerWithOption(tabId, item.id, option, optionLabel(option, t));

  const [only] = options;
  if (!only) return null;
  if (options.length === 1) {
    const label = optionLabel(only, t);
    return (
      <span className={styles.single}>
        <ChatTooltip content={label} description={optionDetail(only, t)}>
          <ChatButton onPress={() => choose(only)}>
            <span className={styles.label}>{label}</span>
          </ChatButton>
        </ChatTooltip>
      </span>
    );
  }
  return (
    <MenuTrigger>
      <ChatButton>
        {t('chat.permission.remember')}
        <ChevronDown {...ICON_XS} />
      </ChatButton>
      <ChatPopover placement="top end" offset={6} width={320}>
        <Menu
          aria-label={t('chat.permission.remember')}
          className={menuClass}
          onAction={(key) => {
            const option = options.find((entry) => String(entry.index) === String(key));
            if (option) choose(option);
          }}
        >
          {options.map((option) => (
            <ChatMenuItem
              key={option.index}
              id={String(option.index)}
              label={optionLabel(option, t)}
              description={optionDetail(option, t)}
            />
          ))}
        </Menu>
      </ChatPopover>
    </MenuTrigger>
  );
}
