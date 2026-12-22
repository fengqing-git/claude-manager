import { Check } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { Spinner } from '@/ui/Spinner';
import { type Card, isOver } from '../model/desk';
import { pageOf, wordsOf } from '../model/entry';
import { type Field, isWay, type Presses } from '../model/presses';
import type { DeskActs } from '../useDesk';
import styles from './CardFoot.module.css';
import { FootButtons, hasButtons } from './FootButtons';
import { FootLine, hasLine } from './FootLine';
import { ReplyField, type ReplyFieldProps } from './ReplyField';
import type { GuardProps } from './useGuard';

export interface CardFootProps {
  card: Card;
  presses: Presses;
  isConnected: boolean;
  guard: GuardProps;
  acts: DeskActs;
}

/** The row to answer in, and over it a line when something stands in the way of an answer. */
export function CardFoot(props: CardFootProps) {
  const { card, presses, isConnected, guard, acts } = props;
  const front = frontOf(card, presses.field);
  const isLined = hasLine(card, isConnected);
  const isAnswered = hasButtons(card, presses);
  const hasWay = !isOver(card) && presses.presses.some(isWay);
  if (!isLined && !front && !isAnswered) return null;
  return (
    <div {...guard} className={styles.foot} data-foot="">
      {isLined && <FootLine card={card} isConnected={isConnected} hasWay={hasWay} acts={acts} />}
      {(front || isAnswered) && (
        <div className={styles.row}>
          {/* The same element all along, so whoever types in it is not thrown out of it. */}
          {front && <FrontPart {...props} front={front} />}
          {isAnswered && (
            <div className={styles.buttons}>
              <FootButtons {...props} />
            </div>
          )}
        </div>
      )}
    </div>
  );
}

/** What stands before the buttons: the words, or where the answer is now. */
type Front =
  | { kind: 'field'; field: Field; isStill: boolean; isBusy: boolean }
  /** Words that nothing will be done with any more: theirs to take along. */
  | { kind: 'draft' }
  | { kind: 'soon' }
  | { kind: 'sending' | 'starting' }
  | { kind: 'sent' };

function frontOf(card: Card, field: Field | null): Front | null {
  const { entry } = card;
  if (isOver(card)) return wordsOf(entry) === '' ? null : { kind: 'draft' };
  const { picked, typed } = pageOf(entry);
  const isOwn = picked.length === 0 && typed.trim() !== '';
  const { phase } = entry;
  switch (phase.kind) {
    case 'sent':
    case 'starting':
      return { kind: phase.kind };
    case 'counting':
      return field && isOwn
        ? { kind: 'field', field, isStill: true, isBusy: false }
        : { kind: 'soon' };
    case 'sending': {
      const isAnswer = phase.reply.kind === 'answers';
      if (isAnswer && !isOwn) return { kind: 'sending' };
      const isBusy = isAnswer || phase.reply.kind === 'say';
      return field ? { kind: 'field', field, isStill: true, isBusy } : null;
    }
    default:
      return field ? { kind: 'field', field, isStill: false, isBusy: false } : null;
  }
}

function FrontPart({ front, ...props }: CardFootProps & { front: Front }) {
  const { t } = useTranslation();
  const { card } = props;
  const { phase } = card.entry;
  if (front.kind === 'field' || front.kind === 'draft') return <Words {...props} front={front} />;
  if (front.kind === 'soon') return <span className={styles.note}>{t('notices.undo.soon')}</span>;
  if (front.kind === 'sending' || front.kind === 'starting') {
    return (
      <span className={styles.note}>
        <Spinner size="small" />
        {t(`notices.state.${front.kind}`)}
      </span>
    );
  }
  if (phase.kind !== 'sent') return null;
  return (
    <span className={styles.note} data-sent="">
      <span className={styles.done}>
        <Check size={11} strokeWidth={3.6} aria-hidden="true" />
      </span>
      {t(`notices.state.${phase.outcome}`)}
    </span>
  );
}

type Words = Pick<ReplyFieldProps, 'label' | 'placeholder' | 'onSend'>;

/** What the field is for, and what Return does with the words. It never says yes to anything. */
function useWords(field: Field, words: string, { card: { id }, acts }: CardFootProps): Words {
  const { t } = useTranslation();
  switch (field) {
    case 'own':
      return {
        label: t('notices.field.ownLabel'),
        placeholder: t('notices.field.own'),
        onSend: () => acts.submit(id, true),
      };
    case 'reason':
      return {
        label: t('notices.field.reasonLabel'),
        placeholder: t('notices.field.reason'),
        onSend: () => acts.decide(id, { kind: 'deny', note: words }),
      };
    case 'change':
      return {
        label: t('notices.field.changeLabel'),
        placeholder: t('notices.field.change'),
        onSend: () => acts.decide(id, { kind: 'keepPlanning', note: words }),
      };
    case 'reply':
      return {
        label: t('notices.field.replyLabel'),
        placeholder: t('notices.field.reply'),
        onSend: () => acts.decide(id, { kind: 'say', text: words }),
      };
  }
}

function Words({
  front,
  ...props
}: CardFootProps & { front: Extract<Front, { kind: 'field' | 'draft' }> }) {
  const { card, acts, isConnected } = props;
  const { t } = useTranslation();
  const isDraft = front.kind === 'draft';
  const field = isDraft ? 'own' : front.field;
  const typed = isDraft ? wordsOf(card.entry) : pageOf(card.entry).typed;
  const words = useWords(field, typed.trim(), props);
  const hasArrow = !isDraft && isConnected && (field === 'own' || field === 'reply');
  return (
    <ReplyField
      {...words}
      label={isDraft ? t('notices.draft') : words.label}
      value={typed}
      isReadOnly={isDraft || front.isStill}
      isBusy={!isDraft && front.isBusy}
      sendLabel={hasArrow ? t('notices.field.send') : undefined}
      onType={(text) => acts.type(card.id, text)}
      onKeyboard={acts.keyboard}
    />
  );
}
