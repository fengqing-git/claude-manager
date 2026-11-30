import { X } from 'lucide-react';
import {
  type ChangeEvent,
  type ClipboardEvent,
  type KeyboardEvent,
  type MouseEvent,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { Dialog, Popover } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { showChatPane } from '@/features/claudeChat/bridgeSession';
import chat from '@/features/claudeChat/Composer.module.css';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { imageExtension, MAX_PROMPT_CHARS } from '@/features/claudeChat/composerFiles';
import {
  addDraftImages,
  readDraft,
  removeDraftImage,
  setDraftText,
  useDraft,
} from '@/features/claudeChat/draft/draftStore';
import { imageUrl } from '@/features/claudeChat/kit/imageBlobs';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { MentionMenu } from '@/features/claudeChat/mention/MentionMenu';
import {
  type MentionGroups,
  type TextAt,
  useMentionMenu,
  withMentionStart,
} from '@/features/claudeChat/mention/useMentionMenu';
import { PlusMenu } from '@/features/claudeChat/PlusMenu';
import { SendControls } from '@/features/claudeChat/SendControls';
import { slashRoute } from '@/features/claudeChat/slashRoutes';
import { UsagePanel } from '@/features/claudeChat/UsageMeter';
import usage from '@/features/claudeChat/UsageMeter.module.css';
import { useFieldLayout } from '@/features/claudeChat/useFieldLayout';
import { useSendHold } from '@/features/claudeChat/useSendHold';
import * as daemon from '@/features/claudeChat/viewer/daemonChat';
import { screenImages } from '@/features/team/steer/steerImages';
import type { Team, TeamMemberName } from '@/ipc/types';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { NEW_GOAL_BOX, useLeadFocusTarget } from './focusLead';
import { goalOfChatKey } from './leadChat';
import { leadSlashOf } from './leadSlash';
import { useTeamMentions } from './useTeamMentions';

export type ComposerTarget =
  /** A running goal's conversation, under the chat's key for it. */
  | {
      kind: 'chat';
      chatKey: string;
      /** Who answers; a bare name from views that know no more. */
      lead: TeamMemberName | string | null;
      isOpen: boolean;
      closedHint?: string;
    }
  /** A goal to start: what is sent becomes its first message. */
  | {
      kind: 'start';
      draftKey: string;
      isPending: boolean;
      /** Why no goal can start now (the team has no 監工 account), said in the box. */
      blocked?: string;
      onStart: (text: string) => void;
    };

/**
 * The box under 監工's conversation, the account chat's own message box (its classes, ＋, the `@`
 * list and Send) without what is set elsewhere: no model, effort or mode under it. `@` names the
 * team's roles and members as well as the conversation's files; a goal still to start has no
 * conversation to list files from, nor pictures.
 */
export function LeadComposer({ team, target }: { team: Team; target: ComposerTarget }) {
  const { t } = useTranslation();
  const key = target.kind === 'chat' ? target.chatKey : target.draftKey;
  const { text, images } = useDraft(key);
  const field = useRef<HTMLTextAreaElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  // The conversation's own usage and MCP panel, which `/mcp` and `/usage` open here.
  const [panel, setPanel] = useState<'usage' | 'mcp' | null>(null);
  // Where the caret goes once a mention is in the field.
  const caret = useRef<number | null>(null);
  const sendHold = useSendHold();
  const isSending = useRef(false);
  const isWorking = useChatStore((state) =>
    target.kind === 'chat' ? state.chats[target.chatKey]?.isRunning === true : false,
  );
  const waiting = useChatStore((state) =>
    target.kind === 'chat' ? (state.chats[target.chatKey]?.waiting.length ?? 0) : 0,
  );
  // A conversation whose watch ended (its lead's Linux stopped) takes no message until it is back.
  const isStopped = useChatStore((state) =>
    target.kind === 'chat' ? state.chats[target.chatKey]?.phase === 'unavailable' : false,
  );
  const isOpen =
    target.kind === 'chat'
      ? target.isOpen && !isStopped
      : !target.isPending && target.blocked === undefined;
  const isPending = target.kind === 'start' && target.isPending;
  const hasDraft = text.length > 0 || images.length > 0;
  const hasContent = text.trim() !== '' || images.length > 0;
  const canSend = isOpen && !isPending && hasContent;
  const isTall = useFieldLayout(field, text);
  useLeadFocusTarget(field, target.kind === 'chat' ? goalOfChatKey(target.chatKey) : NEW_GOAL_BOX);

  const people = useTeamMentions(team);
  const groups: MentionGroups = {
    extra: { label: t('teams.composer.mentionTeam'), items: people },
    files: target.kind === 'chat' ? { label: t('teams.composer.mentionFiles') } : null,
    emptyText: t(
      target.kind === 'chat' ? 'teams.composer.mentionEmpty' : 'teams.composer.mentionEmptyTeam',
    ),
  };
  const setText = (next: string) => setDraftText(key, next);
  const focusField = () => field.current?.focus({ preventScroll: true });
  const insertText = (next: TextAt) => {
    caret.current = next.caret;
    setText(next.text);
  };
  const mention = useMentionMenu(key, field, text, {
    isEnabled: isOpen,
    onInsert: insertText,
    groups,
  });
  const caretIn = (current: string) => field.current?.selectionEnd ?? current.length;

  // biome-ignore lint/correctness/useExhaustiveDependencies: runs whenever the text changes.
  useLayoutEffect(() => {
    const at = caret.current;
    caret.current = null;
    if (at !== null) field.current?.setSelectionRange(at, at);
  }, [text]);

  const addImages = (files: readonly Blob[]) => {
    if (target.kind !== 'chat') return;
    const { accepted, tooLarge, unsupported } = screenImages(files);
    if (tooLarge > 0) showToast({ title: t('chat.image.tooLarge'), tone: 'warn' });
    if (unsupported > 0) showToast({ title: t('teamSteer.image.unsupported'), tone: 'warn' });
    const pending = accepted.map((file) => ({
      id: crypto.randomUUID(),
      ext: imageExtension(file.type) ?? 'png',
      file,
      preview: imageUrl(file),
    }));
    if (pending.length > 0 && addDraftImages(key, pending) > 0) {
      showToast({ title: t('chat.image.tooMany'), tone: 'warn' });
    }
  };

  const deliver = async () => {
    if (target.kind !== 'chat') return;
    const typed = readDraft(key).text.trim();
    const slash = images.length === 0 ? leadSlashOf(typed) : 'send';
    const outcome = await daemon.sendDraft(target.chatKey, false);
    // A menu opens in the terminal: its sheet comes up to answer it (the engine opens it itself
    // for the commands it knows draw there).
    if (slash === 'terminal' && outcome === 'sent' && slashRoute(typed) !== 'terminal') {
      showChatPane(target.chatKey, 'terminal');
    }
    if (outcome === 'sent' || outcome === 'queued') {
      const name = typeof target.lead === 'string' ? target.lead : target.lead?.name;
      announce(t('teams.composer.sent', { name: name ?? t('teams.composer.lead') }));
    } else if (outcome === 'full') {
      showToast({ title: t('teams.composer.queueFull'), tone: 'warn' });
    } else if (outcome === 'kept') {
      showToast({ title: t('teams.composer.notSent'), tone: 'warn' });
    }
  };

  const send = async () => {
    if (!canSend || isSending.current) return;
    if (target.kind === 'start') {
      target.onStart(readDraft(key).text.trim());
      return;
    }
    const typed = readDraft(key).text.trim();
    if (images.length === 0 && leadSlashOf(typed) === 'panel') {
      // The app answers it, and the panel keeps the keyboard: nothing goes into the terminal to
      // hold it with a menu.
      setPanel(typed.startsWith('/mcp') ? 'mcp' : 'usage');
      setText('');
      return;
    }
    isSending.current = true;
    try {
      // Stop stays away a moment after the box empties, out of reach of a second click.
      await sendHold.hold(deliver());
    } finally {
      isSending.current = false;
      focusField();
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    // Enter while composing Chinese confirms the candidate; it doesn't send.
    if (isComposing(event)) return;
    if (mention.onKeyDown(event)) return;
    if (event.key !== 'Enter' || event.shiftKey) return;
    event.preventDefault();
    void send();
  };

  const onPaste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    const files = Array.from(event.clipboardData.files).filter((file) =>
      file.type.startsWith('image/'),
    );
    if (files.length === 0 || target.kind !== 'chat') return;
    event.preventDefault();
    addImages(files);
  };

  const onPick = (event: ChangeEvent<HTMLInputElement>) => {
    addImages(Array.from(event.target.files ?? []));
    event.target.value = '';
  };

  // The whole box is the text field, except for the controls in it.
  const onFrameMouseDown = (event: MouseEvent<HTMLDivElement>) => {
    const element = event.target as HTMLElement;
    if (!event.currentTarget.contains(element)) return;
    if (element.closest('button, textarea, input, img')) return;
    event.preventDefault();
    focusField();
  };

  const placeholder =
    target.kind === 'start'
      ? (target.blocked ?? t('teams.composer.startPlaceholder'))
      : isStopped
        ? t('teams.composer.stopped')
        : !target.isOpen && target.closedHint
          ? target.closedHint
          : t('teams.composer.placeholder');

  return (
    <div ref={frame} className={chat.frame}>
      {target.kind === 'chat' && (
        <Popover
          triggerRef={frame}
          isOpen={panel !== null}
          onOpenChange={(isOpen) => !isOpen && setPanel(null)}
          placement="top end"
          offset={10}
          className={usage.popover}
        >
          <Dialog className={usage.panel} aria-label={t('chat.usage.title')}>
            {({ close }) => (
              <UsagePanel tabId={target.chatKey} onClose={close} opensMcp={panel === 'mcp'} />
            )}
          </Dialog>
        </Popover>
      )}
      <div className={chat.box}>
        <div className={chat.anchor}>
          <MentionMenu mention={mention} />
          {/* biome-ignore lint/a11y/noStaticElementInteractions: a larger target for the field inside. */}
          <div
            className={chat.input}
            data-field-row
            data-tall={isTall || undefined}
            data-held={isPending || undefined}
            onMouseDown={onFrameMouseDown}
          >
            {images.length > 0 && (
              <ul className={chat.images} aria-label={t('chat.image.attached')}>
                {images.map((image) => (
                  <li key={image.id} className={chat.image}>
                    <img src={image.preview} alt={t('chat.image.preview')} />
                    <button
                      type="button"
                      className={chat.removeImage}
                      aria-label={t('chat.image.remove')}
                      onClick={() => removeDraftImage(key, image.id)}
                    >
                      <X size={11} strokeWidth={2} aria-hidden="true" />
                    </button>
                  </li>
                ))}
              </ul>
            )}
            {target.kind === 'chat' && (
              <input
                ref={picker}
                type="file"
                accept="image/png,image/jpeg,image/gif,image/webp"
                multiple
                hidden
                onChange={onPick}
              />
            )}
            <PlusMenu
              isDisabled={!isOpen}
              onImages={target.kind === 'chat' ? () => picker.current?.click() : undefined}
              onMention={() => {
                const next = withMentionStart(text, caretIn(text));
                mention.note(next);
                insertText(next);
              }}
              mentionLabel={t(
                target.kind === 'chat'
                  ? 'teams.composer.mentionAdd'
                  : 'teams.composer.mentionAddTeam',
              )}
              onDone={focusField}
            />
            <div className={chat.slot}>
              <textarea
                ref={field}
                className={chat.field}
                rows={1}
                maxLength={MAX_PROMPT_CHARS}
                value={text}
                placeholder={placeholder}
                disabled={!isOpen && text === ''}
                readOnly={isPending}
                // Prompts carry commands and paths: macOS must not capitalize or correct them.
                spellCheck={false}
                autoCapitalize="off"
                autoComplete="off"
                autoCorrect="off"
                aria-label={
                  target.kind === 'start'
                    ? t('teams.composer.startLabel')
                    : t('teams.composer.label')
                }
                {...mention.fieldProps}
                onChange={(event) => {
                  setText(event.target.value);
                  mention.track();
                }}
                onKeyDown={onKeyDown}
                onPaste={onPaste}
              />
            </div>
            <SendControls
              tabId={key}
              isWorking={isWorking}
              hasDraft={hasDraft}
              isHolding={sendHold.isHolding}
              waiting={waiting}
              isFull={false}
              canSend={canSend}
              onSend={() => void send()}
            />
          </div>
        </div>
      </div>
    </div>
  );
}
