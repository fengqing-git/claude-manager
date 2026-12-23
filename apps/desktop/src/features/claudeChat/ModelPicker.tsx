import { TriangleAlert, Zap } from 'lucide-react';
import { type KeyboardEvent, useState } from 'react';
import { Button, Menu, MenuSection, MenuTrigger, SubmenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { shortcutLabel } from '@/lib/platform';
import { classNames } from '@/ui/classNames';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { showChatPane } from './chatActions';
import { DOCUMENTED_STYLES, isBusy } from './chatModel';
import { useChatStore } from './chatStore';
import { sendMessage } from './composerSend';
import { switchEffort } from './effortSwitch';
import { afterOverlayCloses } from './kit/afterOverlayCloses';
import {
  ChatMenuHeader,
  ChatMenuItem,
  ChatMenuSeparator,
  ChatPopover,
  menuClass,
  type RowState,
} from './kit/ChatMenu';
import { ChatTooltip } from './kit/ChatTooltip';
import { ICON_XS } from './kit/icons';
import {
  effortName,
  isEffort,
  isMain,
  isOlder,
  type ModelChoice,
  modelLabel,
  offeredEfforts,
  rowOf,
} from './modelCatalog';
import { switchModel } from './modelSwitch';
import { EFFORT_ROW, EffortMenu } from './models/EffortMenu';
import { ModelIdDialog } from './models/ModelIdDialog';
import modelMenu from './models/ModelMenu.module.css';
import { MORE_ROW, MoreModels } from './models/MoreModels';
import { SUB_SESSIONS_ROW, SubSessionsRow } from './models/SubSessionsRow';
import { switchSubSessions } from './models/subSessionSwitch';
import { useAsOpened } from './models/useAsOpened';
import { useTabModels } from './models/useModelRows';
import { useSubSessionModels } from './models/useSubSessionModels';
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

// No model is called so: what stands beside them in the menu is told apart.
const FAST_ROW = ':fast';
const STYLE_ROW = ':output-style';
const STYLE_PREFIX = 'style:';
const STYLE_IN_TERMINAL = 'style-in-terminal';
/** Models with a number key of their own. */
const NUMBERED = 9;

/** What the menu is about to list, and the model it is for. */
interface Offer {
  rows: readonly ModelChoice[];
  model: string | null;
  /** The efforts the conversation says that model takes; null while it did not say. */
  efforts: readonly string[] | null;
}

const isBlank = (offer: Offer) => offer.rows.length === 0;

/** The efforts a model takes: as the conversation says, else as its row does, else any there is. */
const effortsOf = ({ rows, model, efforts }: Offer): readonly string[] =>
  efforts ?? rowOf(model, rows)?.efforts ?? offeredEfforts(rows);

/**
 * The session's model and effort, switched with the CLI's own `/model` and `/effort` (the model is
 * kept for new sessions too; the effort, for new tabs in this folder), and its modes. Which there
 * are is Claude Code's to say, for every kind of conversation.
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
  const ownEfforts = useChatStore((state) => state.chats[tabId]?.efforts ?? null);
  const isAtLimit = useChatStore((state) => usageAtLimit(state.chats[tabId]?.usage ?? null));
  const isRunning = useChatStore((state) => state.chats[tabId]?.isRunning ?? false);
  const isUltracode = useChatStore((state) => state.chats[tabId]?.isUltracode ?? false);
  const isWorking = useChatStore((state) => isBusy(state.chats[tabId]));
  const modes = useChatStore((state) => state.chats[tabId]?.modes ?? NO_MODES);
  const isFlashing = useUltracodeFlash(tabId);
  const [isNaming, setIsNaming] = useState(false);

  // The button follows at once; the menu lists what it opened with.
  const shownModel = switchingModel ?? model;
  const latest: Offer = {
    rows: useTabModels(tabId, isOpen),
    model: shownModel,
    // The conversation says what its model takes; for the one it is switching to, the list does.
    efforts: switchingModel === null ? ownEfforts : null,
  };
  const opened = useAsOpened(latest, isOpen, isBlank);
  const { rows } = opened;
  const main = rows.filter(isMain);
  const shownName = modelLabel(shownModel, latest.rows);
  // One in no list, given by its id, is a row of its own while it is in use.
  const currentRow: ModelChoice | null =
    rowOf(shownModel, rows) ??
    (shownModel ? { value: shownModel, name: modelLabel(shownModel, rows) } : null);
  const current = currentRow?.value ?? null;

  const efforts = effortsOf(opened.model === shownModel ? opened : { ...latest, rows });
  const shownEffort = effortsOf(latest).length > 0 ? (switchingEffort ?? effort) : null;
  const shownEffortName = isEffort(shownEffort) ? effortName(shownEffort, t) : null;
  // One that takes none has no such menu; what is on can still be turned off.
  const hasEffortMenu = efforts.length > 0 || isUltracode;

  const runsOn = { model: shownName, effort: shownEffortName };
  const subSessions = useSubSessionModels(
    tabId,
    isOpen,
    shownModel && `${shownModel} ${switchingEffort ?? effort}`,
  );

  const isFast = modes.isFast === true;
  // An unknown model is the CLI's to refuse; one that is on can always be turned off.
  const canRunFast = currentRow === null || supportsFast(currentRow);
  const fastHint =
    !isFast && !canRunFast
      ? t('chat.model.fastUnsupported')
      : isWorking
        ? t('chat.model.busy')
        : undefined;
  /** Why a model can't be picked now; one given by its id has no row. */
  const stateOf = (row: ModelChoice | null): RowState => {
    if (isFast && row && !supportsFast(row)) {
      return { isDisabled: true, hint: t('chat.model.fastBlocksModel') };
    }
    // The CLI switches only between turns, one switch at a time.
    return isWorking || switchingModel !== null
      ? { isDisabled: true, hint: isWorking ? t('chat.model.busy') : undefined }
      : {};
  };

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
    const result = await switchModel(tabId, value);
    // The word asked for may stand for another model: what is in force now has the name.
    const inForce = useChatStore.getState().chats[tabId]?.model ?? value;
    report(result, {
      done: t('chat.model.changed', { name: modelLabel(inForce, rows) }),
      failed: t('chat.model.failed', { name: modelLabel(value, rows) }),
      unconfirmed: t('chat.model.unconfirmed'),
    });
  };
  /** Asks for an id, once the menu has given the focus back to its button. */
  const nameModel = () => {
    onOpenChange(false);
    afterOverlayCloses(() => setIsNaming(true));
  };
  const pickEffort = async (level: string) => {
    onOpenChange(false);
    if (level === shownEffort) return;
    const name = effortName(level, t);
    const result = await switchEffort(tabId, level);
    report(result, {
      done: t('chat.effort.changed', { name }),
      failed: t('chat.effort.failed', { name }),
      unconfirmed: t('chat.effort.unconfirmed'),
    });
  };
  const effortState: RowState =
    isWorking || switchingEffort !== null
      ? { isDisabled: true, hint: isWorking ? t('chat.model.busy') : undefined }
      : {};
  const pickByNumber = (event: KeyboardEvent) => {
    // A submenu's keys pass through here too, by way of its portal; its rows have no numbers.
    if (!event.currentTarget.contains(event.target as Node)) return;
    const row = main.slice(0, NUMBERED)[Number(event.key) - 1];
    if (!row) return;
    event.preventDefault();
    event.stopPropagation();
    if (!stateOf(row).isDisabled) void pick(row.value);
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
  const switchOthers = async () => {
    onOpenChange(false);
    await switchSubSessions(tabId, runsOn);
    subSessions.forget();
  };
  /** The CLI has styles this view was not told of: its own screen lists them all. */
  const chooseStyleInTerminal = async () => {
    onOpenChange(false);
    await sendMessage(tabId, '/config', []);
    showChatPane(tabId, 'terminal');
  };

  return (
    <>
      <MenuTrigger isOpen={isOpen && subSessions.isReady} onOpenChange={onOpenChange}>
        <ChatTooltip
          content={t('chat.model.label')}
          keys={shortcutLabel('⇧⌘I')}
          isDisabled={isOpen}
        >
          <Button
            className={classNames(styles.control, styles.model)}
            onHoverStart={subSessions.askAhead}
            onFocus={subSessions.askAhead}
          >
            <span className={styles.modelName}>{shownName}</span>
            {shownEffortName && <span className={styles.modelEffort}>{shownEffortName}</span>}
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
          <div className={modelMenu.room} onKeyDownCapture={pickByNumber}>
            <Menu
              aria-label={t('chat.model.label')}
              className={classNames(menuClass, modelMenu.menu)}
              selectionMode="single"
              disallowEmptySelection
              selectedKeys={current ? [current] : []}
              onAction={(key) => {
                if (key === FAST_ROW) void toggleFast();
                else if (key === SUB_SESSIONS_ROW) void switchOthers();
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
                    shortcut={index < NUMBERED ? String(index + 1) : undefined}
                    {...stateOf(row)}
                  />
                ))}
                <MoreModels
                  rows={rows.filter(isOlder)}
                  current={main.some((row) => row.value === current) ? null : currentRow}
                  stateOf={stateOf}
                  onPick={(value) => void pick(value)}
                  onNameId={nameModel}
                />
              </MenuSection>
              <ChatMenuSeparator />
              {hasEffortMenu && (
                <EffortMenu
                  efforts={efforts}
                  current={isEffort(shownEffort) ? shownEffort : null}
                  state={effortState}
                  isUltracode={isUltracode}
                  isRunning={isRunning}
                  onPick={(level) => void pickEffort(level)}
                  onToggleUltracode={() => void toggleUltracode()}
                />
              )}
              {hasEffortMenu && <ChatMenuSeparator />}
              {subSessions.others > 0 && (
                <SubSessionsRow
                  tabId={tabId}
                  count={subSessions.others}
                  runsOn={runsOn}
                  isSwitchingItself={switchingModel !== null || switchingEffort !== null}
                />
              )}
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
                      <ChatMenuItem
                        id={STYLE_IN_TERMINAL}
                        label={t('chat.model.styleInTerminal')}
                      />
                    )}
                  </Menu>
                </ChatPopover>
              </SubmenuTrigger>
            </Menu>
          </div>
        </ChatPopover>
      </MenuTrigger>
      <ModelIdDialog
        rows={rows}
        isOpen={isNaming}
        onOpenChange={setIsNaming}
        onPick={(id) => void pick(id)}
      />
    </>
  );
}
