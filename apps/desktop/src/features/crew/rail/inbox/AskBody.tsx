// What 駕駛員 holds for the person, on the tray and in its conversation alike: a question with
// answers to pick from, or something it only tells, and the ways to deal with it.
import { useRef } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewAsk } from '@/ipc/types';
import { Spinner } from '@/ui/Spinner';
import { TalkButton } from '../../ui/TalkButton';
import { CardText } from './CardParts';
import { DueLine } from './DueLine';
import styles from './InboxCard.module.css';
import { OptionButtons } from './OptionButtons';
import { ReplyBox } from './ReplyBox';
import { useAnswers } from './useAnswers';
import { openReply, useReplies } from './useReplies';

export type HeldAsk = Pick<
  CrewAsk,
  'id' | 'kind' | 'text' | 'options' | 'recommended' | 'urgency' | 'due' | 'at'
>;

export function AskBody({ project, goal, ask }: { project: string; goal: string; ask: HeldAsk }) {
  const { t } = useTranslation();
  const card = `ask:${ask.id}`;
  const answers = useAnswers(project, card);
  const isWriting = useReplies((state) => state.open[card] === true);
  const write = useRef<HTMLButtonElement>(null);
  const isReport = ask.kind === 'report';
  const options = ask.options ?? [];
  const send = (answer: string, action = answer) =>
    void answers.answerAsk(goal, ask.id, answer, action);
  return (
    <>
      <DueLine urgency={ask.urgency} due={ask.due} at={ask.at} />
      <CardText text={ask.text} />
      <div className={styles.actions}>
        {options.length > 0 && (
          <OptionButtons
            label={t('crewRail.tray.answers')}
            options={options}
            recommended={ask.recommended}
            running={answers.running}
            onPick={send}
          />
        )}
        {isReport && (
          <TalkButton
            size="small"
            isPending={answers.running === 'dismiss'}
            isDisabled={answers.running !== null && answers.running !== 'dismiss'}
            onPress={() => void answers.dismissAsk(goal, ask.id)}
          >
            {t('crewRail.tray.gotIt')}
          </TalkButton>
        )}
        {!isWriting && (
          <Button ref={write} className={styles.quiet} onPress={() => openReply(card)}>
            {t(isReport ? 'crewRail.tray.reply' : 'crewRail.tray.answer')}
          </Button>
        )}
        {!isReport && (
          <Button
            className={styles.quiet}
            data-end=""
            isPending={answers.running === 'dismiss'}
            isDisabled={answers.running !== null && answers.running !== 'dismiss'}
            onPress={() => void answers.dismissAsk(goal, ask.id)}
          >
            {answers.running === 'dismiss' && <Spinner size="small" />}
            {t('crewRail.tray.dismiss')}
          </Button>
        )}
      </div>
      {isWriting && (
        <ReplyBox
          card={card}
          label={t(isReport ? 'crewRail.tray.replyToLead' : 'crewRail.tray.answerToLead')}
          placeholder={t('crewRail.tray.answerPlaceholder')}
          isSending={answers.running === 'text'}
          onSend={(text) => send(text, 'text')}
          onClose={() => requestAnimationFrame(() => write.current?.focus())}
        />
      )}
    </>
  );
}
