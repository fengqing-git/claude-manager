// What a member waits for the person on: its question, answered in one press or in their own
// words, and a command that waits for their say.
import { TriangleAlert } from 'lucide-react';
import { useMemo, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { TextArea } from '@/ui/TextArea';
import { draftKeyOf } from '../../model/inbox';
import { MemberAvatar } from '../../people/MemberAvatar';
import { WorkerFace } from '../../people/WorkerFace';
import { commandParts } from '../../task/commandText';
import { TalkButton } from '../../ui/TalkButton';
import { CardHead, CardText } from './CardParts';
import type { CardProps } from './cardSetting';
import styles from './InboxCard.module.css';
import { OptionButtons } from './OptionButtons';
import { ReplyBox } from './ReplyBox';
import { useAnswers } from './useAnswers';
import { openReply, setDraft, useReplies } from './useReplies';

function MemberHead({ item, task, setting }: CardProps) {
  const { project, context, onOpen, selection } = setting;
  const member = context.memberOf(task?.member);
  const worker = task?.worker ?? item.worker?.worker;
  const name = task?.memberName ?? item.worker?.name ?? '';
  const id = item.task;
  return (
    <CardHead
      face={
        member ? (
          <MemberAvatar project={project.id} member={member} size={18} />
        ) : (
          worker && <WorkerFace worker={worker} name={name} size={18} />
        )
      }
      who={name}
      about={task?.title ?? item.title}
      at={item.at}
      task={id}
      isMarked={!selection.isOn}
      onOpen={(at) => {
        if (id) onOpen(id, at);
      }}
    />
  );
}

export function QuestionAsk(props: CardProps) {
  const { item, task, setting } = props;
  const { t } = useTranslation();
  const card = draftKeyOf(item);
  const answers = useAnswers(setting.project.id, card);
  const isWriting = useReplies((state) => state.open[card] === true);
  const write = useRef<HTMLButtonElement>(null);
  const title = task?.title ?? item.title ?? '';
  const kind = task?.question?.kind;
  const { task: id, id: question } = item;
  // Claude Manager's own cards are answered where the program shows them.
  if (kind === 'permission' || kind === 'plan' || kind === 'terminal') {
    return (
      <>
        <MemberHead {...props} />
        <CardText text={t(`crewRail.question.you.${kind}`)} />
        <div className={styles.actions}>
          <TalkButton size="small" onPress={() => id && setting.onOpen(id, 'side')}>
            {t('crewRail.tray.openTask')}
          </TalkButton>
        </div>
      </>
    );
  }
  const options = item.options ?? [];
  const send = (answer: string, action = answer) => {
    if (id && question) void answers.answer(id, question, answer, action);
  };
  return (
    <>
      <MemberHead {...props} />
      <CardText text={item.text ?? task?.question?.text ?? ''} />
      <div className={styles.actions}>
        {options.length > 0 && (
          <OptionButtons
            label={t('crewRail.tray.answers')}
            options={options}
            recommended={item.recommended}
            running={answers.running}
            onPick={send}
          />
        )}
        {!isWriting && (
          <Button ref={write} className={styles.quiet} onPress={() => openReply(card)}>
            {t('crewRail.tray.answer')}
          </Button>
        )}
      </div>
      {isWriting && (
        <ReplyBox
          card={card}
          label={t('crewRail.tray.answerTo', { title })}
          placeholder={t('crewRail.tray.answerPlaceholder')}
          isSending={answers.running === 'text'}
          onSend={(text) => send(text, 'text')}
          onClose={() => requestAnimationFrame(() => write.current?.focus())}
        />
      )}
    </>
  );
}

/** A command as the task's approval card shows it: whatever a reader would not see is named. */
function ShownCommand({ command }: { command: string }) {
  const { t } = useTranslation();
  const parts = useMemo(() => commandParts(command), [command]);
  return (
    <>
      <pre className={styles.command}>
        <code>
          {parts.map((part, index) =>
            part.isHidden ? (
              // biome-ignore lint/suspicious/noArrayIndexKey: pieces of one fixed command.
              <mark key={index} className={styles.hidden}>
                {part.text}
              </mark>
            ) : (
              part.text
            ),
          )}
        </code>
      </pre>
      {parts.some((part) => part.isHidden) && (
        <p className={styles.hiddenWarning}>
          <TriangleAlert aria-hidden="true" />
          {t('crewTask.approval.hidden')}
        </p>
      )}
    </>
  );
}

export function ApprovalAsk(props: CardProps) {
  const { item, task, setting } = props;
  const { t } = useTranslation();
  const card = draftKeyOf(item);
  const answers = useAnswers(setting.project.id, card);
  const note = useReplies((state) => state.drafts[card] ?? '');
  const [isNoting, setIsNoting] = useState(false);
  const noteButton = useRef<HTMLButtonElement>(null);
  const command = item.detail ?? task?.question?.command;
  const words = item.text && item.text !== command ? item.text : undefined;
  const title = task?.title ?? item.title ?? '';
  const decide = (approve: boolean) => {
    if (item.task && item.id) {
      void answers.decide(item.task, item.id, approve, note.trim() || undefined);
    }
  };
  return (
    <>
      <MemberHead {...props} />
      <CardText text={words ?? t('crewRail.tray.approvalAsk')} />
      {command && <ShownCommand command={command} />}
      <div className={styles.actions}>
        <TalkButton
          size="small"
          variant="primary"
          aria-label={t('crewRail.tray.approveFor', { title })}
          isPending={answers.running === 'approve'}
          isDisabled={answers.running !== null && answers.running !== 'approve'}
          onPress={() => decide(true)}
        >
          {t('crewRail.tray.approve')}
        </TalkButton>
        <TalkButton
          size="small"
          aria-label={t('crewRail.tray.denyFor', { title })}
          isPending={answers.running === 'deny'}
          isDisabled={answers.running !== null && answers.running !== 'deny'}
          onPress={() => decide(false)}
        >
          {t('crewRail.tray.deny')}
        </TalkButton>
        {!isNoting && note === '' && (
          <Button ref={noteButton} className={styles.quiet} onPress={() => setIsNoting(true)}>
            {t('crewRail.tray.note')}
          </Button>
        )}
      </div>
      {(isNoting || note !== '') && (
        <TextArea
          className={styles.note}
          aria-label={t('crewRail.tray.note')}
          placeholder={t('crewRail.tray.notePlaceholder')}
          rows={2}
          autoFocus={isNoting}
          value={note}
          onChange={(text) => setDraft(card, text)}
          onKeyDown={(event) => {
            // Escape puts the empty box away; with words in it, it stays as it is.
            if (event.key !== 'Escape' || isComposing(event)) return;
            event.preventDefault();
            setIsNoting(false);
            if (note === '') requestAnimationFrame(() => noteButton.current?.focus());
          }}
        />
      )}
    </>
  );
}

/** 監工's hand-in where the project asks first: the command it runs here, then the person's say. */
export function HandInAsk(props: CardProps) {
  const { item, task, setting } = props;
  const { t } = useTranslation();
  const answers = useAnswers(setting.project.id, draftKeyOf(item));
  const command = item.detail;
  const title = task?.title ?? item.title ?? '';
  const id = item.task;
  return (
    <>
      <MemberHead {...props} />
      <CardText text={t('crewRail.tray.handInText')} />
      {command && <ShownCommand command={command} />}
      <div className={styles.actions}>
        <TalkButton
          size="small"
          variant="primary"
          aria-label={t('crewRail.tray.handInFor', { title })}
          isPending={answers.running === 'handIn'}
          onPress={() => id && void answers.handIn(id)}
        >
          {t('crewRail.tray.handIn')}
        </TalkButton>
        <TalkButton size="small" onPress={() => id && setting.onOpen(id, 'side')}>
          {t('crewRail.tray.look')}
        </TalkButton>
      </div>
    </>
  );
}
