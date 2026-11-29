import { TriangleAlert, Zap } from 'lucide-react';
import type { KeyboardEvent } from 'react';
import { Button, Menu, MenuSection, MenuTrigger, SubmenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { shortcutLabel } from '@/lib/platform';
import { classNames } from '@/ui/classNames';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { showChatPane } from './bridgeSession';
import { DOCUMENTED_STYLES, isBusy } from './chatModel';
import { useChatStore } from './chatStore';
import { sendMessage } from './composerSend';
import { switchEffort } from './effortSwitch';
import {
  ChatMenuHeader,
  ChatMenuItem,
  ChatMenuSeparator,
  ChatPopover,
  menuClass,
} from './kit/ChatMenu';
import { ChatTooltip } from './kit/ChatTooltip';
import { ICON_XS } from './kit/icons';
import {
  EFFORTS,
  isEffort,
  MORE_MODELS,
  type ModelChoice,
  mainModels,
  modelLabel,
  modelRowValue,
} from './modelCatalog';
import { switchModel } from './modelSwitch';
import styles from './PromptFooter.module.css';
import {
  isDefaultStyle,
  type ModeSwitchResult,
  NO_MODES,
  supportsFast,
  switchFast,
  switchOutputStyle,
} from './sessionModes';
import { switchUltracode } from './ultracodeControl';
import { usageAtLimit } from './usageLimits';
import { useUltracodeFlash } from './useUltracodeFlash';

const MORE_ROW = 'more-models';
const EFFORT_ROW = 'effort';
const ULTRACODE_ROW = 'ultracode';
const FAST_ROW = 'fast';
const STYLE_ROW = 'output-style';
const STYLE_PREFIX = 'style:';
const STYLE_IN_TERMINAL = 'style-in-terminal';
const NO_OPTIONS: readonly string[] = [];
const NO_CHOICES: readonly ModelChoice[] = [];

/**
 * The session's model and effort, switched with the CLI's own `/model` and `/effort` (the model is
 * kept for new sessions too; the effort, for new tabs in this folder), and its modes.
 */
export function ModelPicker({
  tabId,
  isOpen,
  onOpenChange,
}: {
  tabId: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}) {
  const { t } = useTranslation();
  const model = useChatStore((state) => state.chats[tabId]?.model ?? null);
  const effort = useChatStore((state) => state.chats[tabId]?.effort ?? null);
  const switchingModel = useChatStore((state) => state.chats[tabId]?.switchingModel ?? null);
  const switchingEffort = useChatStore((state) => state.chats[tabId]?.switchingEffort ?? null);
  const options = useChatStore((state) => state.chats[tabId]?.modelOptions ?? NO_OPTIONS);
  const choices = useChatStore((state) => state.chats[tabId]?.modelChoices ?? NO_CHOICES);
  const isAtLimit = useChatStore((state) => usageAtLimit(state.chats[tabId]?.usage ?? null));
  const isRunning = useChatStore((state) => state.chats[tabId]?.isRunning ?? false);
  const isUltracode = useChatStore((state) => state.chats[tabId]?.isUltracode ?? false);
  const isWorking = useChatStore((state) => isBusy(state.chats[tabId]));
  const modes = useChatStore((state) => state.chats[tabId]?.modes ?? NO_MODES);
  const isFlashing = useUltracodeFlash(tabId);

  const main = mainModels(choices, options);
  const current = modelRowValue(switchingModel ?? model, main);
  const currentOlder = MORE_MODELS.find((item) => item.value === current);
  const shownEffort = switchingEffort ?? effort;
  const effortName = isEffort(shownEffort) ? t(`chat.effort.${shownEffort}`) : undefined;
  const shownModel = switchingModel ?? model;
  const shownName = modelLabel(shownModel, main);

  const isFast = modes.isFast === true;
  // An unknown model is the CLI's to refuse; one that is on can always be turned off.
  const canRunFast = shownModel === null || supportsFast(shownModel) || supportsFast(shownName);
  const fastHint =
    !isFast && !canRunFast
      ? t('chat.model.fastUnsupported')
      : isWorking
        ? t('chat.model.busy')
        : undefined;
  const isFastBlocked = (row: ModelChoice) =>
    isFast && !supportsFast(row.value) && !supportsFast(row.name);
  // The CLI switches only between turns, one switch at a time.
  const isBlocked = (row: ModelChoice) =>
    isWorking || switchingModel !== null || isFastBlocked(row);
  const blockedProps = (row: ModelChoice) =>
    isFastBlocked(row)
      ? { isDisabled: true, hint: t('chat.model.fastBlocksModel') }
      : isBlocked(row)
        ? { isDisabled: true, hint: isWorking ? t('chat.model.busy') : undefined }
        : {};

  const styleName = (name: string | null) =>
    isDefaultStyle(name) ? t('chat.model.styleDefault') : (name ?? '');
  const styleKey = (name: string | null) => (isDefaultStyle(name) ? null : name?.toLowerCase());
  const isSameStyle = (first: string | null, second: string | null) =>
    styleKey(first) === styleKey(second);
  const offered = [
    ...new Set(modes.outputStyles.length > 0 ? modes.outputStyles : DOCUMENTED_STYLES),
  ];
  const currentStyle = offered.find((name) => isSameStyle(name, modes.outputStyle));
  const styleHint = modes.isStyleLocked
    ? t('chat.model.styleLocked')
    : isWorking
      ? t('chat.model.busy')
      : undefined;

  /** What became of a switch, said once the menu has closed; another switch running says nothing. */
  const report = (
    result: ModeSwitchResult,
    words: { done: string; failed: string; unconfirmed: string },
  ) => {
    if (result.status === 'done') announce(words.done);
    else if (result.status === 'unconfirmed') {
      showToast({
        title: words.unconfirmed,
        description: t('chat.model.unconfirmedDetail'),
        tone: 'warn',
      });
    } else if (result.status === 'failed') {
      showToast({
        title: words.failed,
        ...(result.refusal ? { description: result.refusal } : {}),
        tone: 'warn',
      });
    }
  };
  const pick = async (value: string) => {
    onOpenChange(false);
    if (value === current) return;
    const name = [...main, ...MORE_MODELS].find((row) => row.value === value)?.name ?? value;
    const result = await switchModel(tabId, value);
    report(result, {
      done: t('chat.model.changed', { name }),
      failed: t('chat.model.failed', { name }),
      unconfirmed: t('chat.model.unconfirmed'),
    });
    // The CLI would have asked first: the conversation says what the switch costs.
    if (result.status === 'done' && result.isReread) {
      useChatStore.getState().notify(tabId, 'model_reread', name);
    }
  };
  const pickEffort = async (level: string) => {
    onOpenChange(false);
    if (level === shownEffort) return;
    const name = isEffort(level) ? t(`chat.effort.${level}`) : level;
    const result = await switchEffort(tabId, level);
    report(result, {
      done: t('chat.effort.changed', { name }),
      failed: t('chat.effort.failed', { name }),
      unconfirmed: t('chat.effort.unconfirmed'),
    });
    if (result.status === 'done' && result.isReread) {
      useChatStore.getState().notify(tabId, 'effort_reread', name);
    }
  };
  // The CLI switches only between turns, one switch at a time.
  const effortProps =
    isWorking || switchingEffort !== null
      ? { isDisabled: true, hint: isWorking ? t('chat.model.busy') : undefined }
      : {};
  const pickByNumber = (event: KeyboardEvent) => {
    // A submenu's keys pass through here too, by way of its portal; its rows have no numbers.
    if (!event.currentTarget.contains(event.target as Node)) return;
    const row = main[Number(event.key) - 1];
    if (!row) return;
    event.preventDefault();
    event.stopPropagation();
    if (!isBlocked(row)) void pick(row.value);
  };
  const toggleUltracode = async () => {
    const isOn = !isUltracode;
    // The menu closes first: what shows that it took is the effect on the box under it.
    onOpenChange(false);
    const result = await switchUltracode(tabId, isOn);
    if (result.status === 'done') {
      announce(t(isOn ? 'chat.effort.ultracodeOn' : 'chat.effort.ultracodeOff'));
    } else if (result.status === 'unconfirmed') {
      showToast({
        title: t('chat.effort.ultracodeUnconfirmed'),
        description: t('chat.effort.ultracodeUnconfirmedDetail'),
        tone: 'warn',
      });
    } else if (result.status === 'failed') {
      showToast({
        title: t('chat.effort.ultracodeFailed'),
        ...(result.refusal ? { description: result.refusal } : {}),
        tone: 'warn',
      });
    }
  };
  const toggleFast = async () => {
    const isOn = !isFast;
    onOpenChange(false);
    report(await switchFast(tabId, isOn), {
      done: t(isOn ? 'chat.model.fastOn' : 'chat.model.fastOff'),
      failed: t(isOn ? 'chat.model.fastFailedOn' : 'chat.model.fastFailedOff'),
      unconfirmed: t('chat.model.fastUnconfirmed'),
    });
  };
  const chooseStyle = async (name: string) => {
    onOpenChange(false);
    if (isSameStyle(name, modes.outputStyle)) return;
    report(await switchOutputStyle(tabId, name), {
      done: t('chat.model.styleChanged', { name: styleName(name) }),
      failed: t('chat.model.styleFailed'),
      unconfirmed: t('chat.model.styleUnconfirmed'),
    });
  };
  /** The CLI has styles this view was not told of: its own screen lists them all. */
  const chooseStyleInTerminal = async () => {
    onOpenChange(false);
    await sendMessage(tabId, '/config', []);
    showChatPane(tabId, 'terminal');
  };

  return (
    <MenuTrigger isOpen={isOpen} onOpenChange={onOpenChange}>
      <ChatTooltip content={t('chat.model.label')} keys={shortcutLabel('⇧⌘I')} isDisabled={isOpen}>
        <Button className={classNames(styles.control, styles.model)}>
          <span className={styles.modelName}>{shownName}</span>
          {effortName && <span className={styles.modelEffort}>{effortName}</span>}
          {isUltracode && (
            <span className={styles.ultracode} data-flash={isFlashing || undefined}>
              {t('chat.effort.ultracode')}
            </span>
          )}
          {isFast && (
            <Zap
              size={12}
              strokeWidth={1.5}
              fill="currentColor"
              role="img"
              aria-label={t('chat.model.fast')}
              className={styles.fast}
            />
          )}
          {isAtLimit && <TriangleAlert {...ICON_XS} className={styles.modelWarn} />}
        </Button>
      </ChatTooltip>
      <ChatPopover placement="top end" offset={4} width={280}>
        <div onKeyDownCapture={pickByNumber}>
          <Menu
            aria-label={t('chat.model.label')}
            className={menuClass}
            selectionMode="single"
            disallowEmptySelection
            selectedKeys={current ? [current] : []}
            onAction={(key) => {
              if (key === FAST_ROW) void toggleFast();
              else if (key !== MORE_ROW && key !== EFFORT_ROW && key !== STYLE_ROW) {
                void pick(String(key));
              }
            }}
          >
            <MenuSection aria-label={t('chat.model.header')}>
              <ChatMenuHeader>{t('chat.model.header')}</ChatMenuHeader>
              {main.map((row, index) => (
                <ChatMenuItem
                  key={row.value}
                  id={row.value}
                  label={row.name}
                  description={row.description}
                  shortcut={String(index + 1)}
                  {...blockedProps(row)}
                />
              ))}
              <SubmenuTrigger>
                <ChatMenuItem
                  id={MORE_ROW}
                  label={t('chat.model.more')}
                  current={currentOlder?.name}
                />
                <ChatPopover offset={6} width={160}>
                  <Menu
                    aria-label={t('chat.model.more')}
                    className={menuClass}
                    selectionMode="single"
                    disallowEmptySelection
                    selectedKeys={currentOlder ? [currentOlder.value] : []}
                    onAction={(key) => void pick(String(key))}
                  >
                    {MORE_MODELS.map((row) => (
                      <ChatMenuItem
                        key={row.value}
                        id={row.value}
                        label={row.name}
                        {...blockedProps(row)}
                      />
                    ))}
                  </Menu>
                </ChatPopover>
              </SubmenuTrigger>
            </MenuSection>
            <ChatMenuSeparator />
            <SubmenuTrigger>
              <ChatMenuItem id={EFFORT_ROW} label={t('chat.effort.label')} current={effortName} />
              <ChatPopover offset={6} width={200}>
                <Menu
                  aria-label={t('chat.effort.label')}
                  className={menuClass}
                  selectionMode="single"
                  disallowEmptySelection
                  selectedKeys={isEffort(shownEffort) ? [shownEffort] : []}
                  onAction={(key) => {
                    if (key === ULTRACODE_ROW) void toggleUltracode();
                    else void pickEffort(String(key));
                  }}
                >
                  <MenuSection aria-label={t('chat.effort.header')}>
                    <ChatMenuHeader>{t('chat.effort.header')}</ChatMenuHeader>
                    {EFFORTS.map((level) => (
                      <ChatMenuItem
                        key={level}
                        id={level}
                        label={t(`chat.effort.${level}`)}
                        {...effortProps}
                      />
                    ))}
                  </MenuSection>
                  <ChatMenuSeparator />
                  <MenuSection
                    aria-label={t('chat.effort.ultracode')}
                    selectionMode="multiple"
                    selectedKeys={isUltracode ? [ULTRACODE_ROW] : []}
                  >
                    <ChatMenuItem
                      id={ULTRACODE_ROW}
                      label={t('chat.effort.ultracode')}
                      isAccent
                      isDisabled={isRunning}
                      hint={isRunning ? t('chat.effort.ultracodeBusy') : undefined}
                    />
                  </MenuSection>
                </Menu>
              </ChatPopover>
            </SubmenuTrigger>
            <ChatMenuSeparator />
            <MenuSection
              aria-label={t('chat.model.fast')}
              selectionMode="multiple"
              selectedKeys={isFast ? [FAST_ROW] : []}
            >
              <ChatMenuItem
                id={FAST_ROW}
                label={t('chat.model.fast')}
                description={t('chat.model.fastDetail')}
                isDisabled={fastHint !== undefined || modes.isSwitchingFast}
                hint={fastHint}
              />
            </MenuSection>
            <SubmenuTrigger>
              <ChatMenuItem
                id={STYLE_ROW}
                label={t('chat.model.style')}
                current={styleName(modes.outputStyle)}
                isDisabled={styleHint !== undefined || modes.isSwitchingStyle}
                hint={styleHint}
              />
              <ChatPopover offset={6} width={220}>
                <Menu
                  aria-label={t('chat.model.style')}
                  className={menuClass}
                  onAction={(key) => {
                    const id = String(key);
                    if (id === STYLE_IN_TERMINAL) void chooseStyleInTerminal();
                    else void chooseStyle(id.slice(STYLE_PREFIX.length));
                  }}
                >
                  <MenuSection
                    aria-label={t('chat.model.styleHeader')}
                    selectionMode="single"
                    disallowEmptySelection
                    selectedKeys={currentStyle ? [`${STYLE_PREFIX}${currentStyle}`] : []}
                  >
                    <ChatMenuHeader>{t('chat.model.styleHeader')}</ChatMenuHeader>
                    {offered.map((name) => (
                      <ChatMenuItem
                        key={name}
                        id={`${STYLE_PREFIX}${name}`}
                        label={styleName(name)}
                      />
                    ))}
                  </MenuSection>
                  {!modes.isStyleListComplete && <ChatMenuSeparator />}
                  {!modes.isStyleListComplete && (
                    <ChatMenuItem id={STYLE_IN_TERMINAL} label={t('chat.model.styleInTerminal')} />
                  )}
                </Menu>
              </ChatPopover>
            </SubmenuTrigger>
          </Menu>
        </div>
      </ChatPopover>
    </MenuTrigger>
  );
}
