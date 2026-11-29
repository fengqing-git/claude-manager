import { Plus, X } from 'lucide-react';
import {
  type ChangeEvent,
  type ClipboardEvent,
  type KeyboardEvent,
  type MouseEvent,
  useId,
  useRef,
} from 'react';
import { useTranslation } from 'react-i18next';
import chat from '@/features/claudeChat/Composer.module.css';
import { imageExtension } from '@/features/claudeChat/composerFiles';
import {
  addDraftImages,
  removeDraftImage,
  setDraftText,
  useDraft,
} from '@/features/claudeChat/draft/draftStore';
import { ChatIconButton } from '@/features/claudeChat/kit/ChatButton';
import { DROP_OWNER } from '@/features/claudeChat/kit/dropOwner';
import { ICON } from '@/features/claudeChat/kit/icons';
import { imageUrl } from '@/features/claudeChat/kit/imageBlobs';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { useFieldLayout } from '@/features/claudeChat/useFieldLayout';
import { useCollaborator } from '@/features/team/collaborator';
import type { TeamInput, TeamJob, TeamSteerWhen } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { SteerControls } from './SteerControls';
import { SteerHint } from './SteerHint';
import { MAX_STEER_BYTES, screenImages, utf8Length } from './steerImages';
import { canSteer, defaultWhen, type SteerMode, steerMode, urgentWhen } from './steerMode';
import styles from './TaskComposer.module.css';
import { useSteerAction } from './useSteerAction';
import { useSteerDrop } from './useSteerDrop';
import { steerDraftKey, useSteerSend } from './useSteerSend';

const SENT = {
  now: 'teamSteer.sent.now',
  after_run: 'teamSteer.sent.afterRun',
  interrupt: 'teamSteer.sent.interrupt',
} as const satisfies Record<TeamSteerWhen, string>;

/**
 * The message box under a delegated task, the chat's own in look and keys: the person's words
 * and photos reach the helper at any time. How they get there follows the task (steerMode): read
 * at the helper's next step, held until its step ends or sent with an interruption, or the start
 * of another run once it stopped. What is typed belongs to the task and outlives the view.
 */
export function TaskComposer({
  job,
  input,
  compact,
  placeholder,
}: {
  job: TeamJob;
  input: TeamInput | null;
  /** Inside the task's card in the conversation: a lighter, shorter box. */
  compact?: boolean;
  /** What the open box says before anything is typed, in place of the chat's own words. */
  placeholder?: string;
}) {
  const { t } = useTranslation();
  const key = steerDraftKey(job.id);
  const { text, images } = useDraft(key);
  const helper = useCollaborator(job).name;
  const mode: SteerMode = steerMode(job, input);
  const isOpen = canSteer(mode);
  const frame = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const hintId = useId();
  const steer = useSteerSend();
  const isSending = steer.isPending && steer.variables?.job.id === job.id;
  const message = text.trim();
  const bytes = utf8Length(message);
  const isTooLong = bytes > MAX_STEER_BYTES;
  const hasDraft = text !== '' || images.length > 0;
  const hasContent = message !== '' || images.length > 0;
  const canSend = isOpen && !isSending && !isTooLong && hasContent;
  const isTall = useFieldLayout(field, text);

  const focusField = () => field.current?.focus({ preventScroll: true });

  const addImages = (files: readonly Blob[], unreadable = 0) => {
    const { accepted, tooLarge, unsupported } = screenImages(files);
    const warn = (title: string, description?: string) =>
      showToast({ title, description, tone: 'warn' });
    if (tooLarge > 0) warn(t('chat.image.tooLarge'));
    if (unsupported > 0) warn(t('teamSteer.image.unsupported'));
    if (unreadable > 0) warn(t('teamSteer.drop.unreadable'), t('teamSteer.drop.unreadableHint'));
    if (accepted.length === 0) return;
    const pending = accepted.map((file) => ({
      id: crypto.randomUUID(),
      ext: imageExtension(file.type) ?? 'png',
      file,
      preview: imageUrl(file),
    }));
    if (addDraftImages(key, pending) > 0) warn(t('chat.image.tooMany'));
  };

  const isDropping = useSteerDrop(frame, isOpen && !isSending, addImages);

  const send = (when: TeamSteerWhen) => {
    if (!canSend) return;
    steer.mutate(
      { job, when },
      {
        onSuccess: () => {
          settle();
          announce(t(SENT[when], { helper }));
          focusField();
        },
      },
    );
  };

  const { action, choices, settle } = useSteerAction(
    job,
    mode,
    helper,
    { hasContent, canSend },
    send,
  );

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    // Enter while composing Chinese confirms the candidate; it doesn't send.
    if (isComposing(event)) return;
    // Esc here is this box's: in a conversation's card it must not stop that conversation's turn.
    if (event.key === 'Escape') {
      event.preventDefault();
      return;
    }
    if (event.key !== 'Enter' || event.shiftKey) return;
    event.preventDefault();
    send(event.metaKey || event.ctrlKey ? urgentWhen(mode) : defaultWhen(mode));
  };

  const onPaste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    const files = Array.from(event.clipboardData.files);
    if (!files.some((file) => file.type.startsWith('image/'))) return;
    event.preventDefault();
    if (isOpen && !isSending) addImages(files.filter((file) => file.type.startsWith('image/')));
  };

  const onPick = (event: ChangeEvent<HTMLInputElement>) => {
    addImages(Array.from(event.target.files ?? []));
    event.target.value = '';
  };

  // The whole box is the text field, except for the controls in it.
  const onFrameMouseDown = (event: MouseEvent<HTMLDivElement>) => {
    const target = event.target as HTMLElement;
    if (!event.currentTarget.contains(target)) return;
    if (target.closest('button, textarea, input, img')) return;
    event.preventDefault();
    focusField();
  };

  const isFieldOff = !isOpen && !hasDraft;
  return (
    <div
      ref={frame}
      className={classNames(chat.frame, styles.frame)}
      data-compact={compact || undefined}
      data-closed={!isOpen || undefined}
      {...{ [DROP_OWNER]: '' }}
    >
      <div className={classNames(chat.box, styles.box)}>
        {/* biome-ignore lint/a11y/noStaticElementInteractions: a larger target for the field inside. */}
        <div
          className={chat.input}
          data-field-row
          data-tall={isTall || undefined}
          data-held={isSending || (!isOpen && hasDraft) || undefined}
          data-drop={isDropping || undefined}
          onMouseDown={onFrameMouseDown}
        >
          {images.length > 0 && (
            <ul className={chat.images} aria-label={t('chat.image.attached')}>
              {images.map((image) => (
                <li key={image.id} className={chat.image}>
                  <img src={image.preview} alt={t('chat.image.preview')} />
                  {isOpen && !isSending && (
                    <button
                      type="button"
                      className={chat.removeImage}
                      aria-label={t('chat.image.remove')}
                      onClick={() => removeDraftImage(key, image.id)}
                    >
                      <X size={11} strokeWidth={2} aria-hidden="true" />
                    </button>
                  )}
                </li>
              ))}
            </ul>
          )}
          <input
            ref={picker}
            type="file"
            accept="image/png,image/jpeg,image/gif,image/webp"
            multiple
            hidden
            onChange={onPick}
          />
          <ChatIconButton
            label={t('chat.image.add')}
            icon={<Plus {...ICON} />}
            isDisabled={!isOpen || isSending}
            onPress={() => picker.current?.click()}
          />
          <div className={chat.slot}>
            <textarea
              ref={field}
              className={classNames(chat.field, styles.field)}
              rows={1}
              value={text}
              disabled={isFieldOff}
              readOnly={isSending || (!isOpen && hasDraft)}
              // Messages carry commands and paths: macOS must not capitalize or correct them.
              spellCheck={false}
              autoCapitalize="off"
              autoComplete="off"
              autoCorrect="off"
              placeholder={
                mode.kind === 'closed'
                  ? t(`teamSteer.hint.${mode.reason}`, { helper })
                  : isDropping
                    ? t('chat.drop.hint')
                    : // In the card, the conversation's own box sits right below: this one names who reads it.
                      compact
                      ? t('teamSteer.compactPlaceholder', { helper })
                      : (placeholder ?? t('chat.placeholder'))
              }
              aria-label={t('teamSteer.label', { helper })}
              aria-describedby={hintId}
              aria-invalid={isTooLong || undefined}
              onChange={(event) => setDraftText(key, event.target.value)}
              onKeyDown={onKeyDown}
              onPaste={onPaste}
            />
          </div>
          <SteerControls action={action} choices={choices} />
          {isDropping && hasDraft && (
            <span className={chat.dropHint} aria-hidden="true">
              {t('chat.drop.hint')}
            </span>
          )}
        </div>
      </div>
      <SteerHint
        id={hintId}
        mode={mode}
        helper={helper}
        bytes={bytes}
        isHidden={mode.kind === 'closed' && !hasDraft}
      />
    </div>
  );
}
