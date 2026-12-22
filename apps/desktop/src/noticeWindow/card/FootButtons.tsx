import type { TFunction } from 'i18next';
import type { CSSProperties } from 'react';
import { useTranslation } from 'react-i18next';
import { UNDO_MS } from '../model/clocks';
import { type Card, isOver } from '../model/desk';
import { hasWords, isGiven, pageOf, questionsOf, type Reply, wordsOf } from '../model/entry';
import { isWay, type Press, type Presses } from '../model/presses';
import type { CardFootProps } from './CardFoot';
import { CopyButton } from './CopyButton';
import styles from './FootButtons.module.css';
import { PushButton } from './PushButton';

export function hasButtons(card: Card, { presses }: Presses): boolean {
  if (isOver(card)) return hasWords(card.entry);
  const { phase, page } = card.entry;
  if (phase.kind === 'sent' || phase.kind === 'starting') return false;
  if (phase.kind === 'counting') return true;
  if (phase.kind === 'sending' && phase.reply.kind === 'answers') return false;
  return presses.length > 0 || questionsOf(card.notice)[page]?.isMulti === true;
}

/** The buttons of a card's last row, the expected one last. */
export function FootButtons(props: CardFootProps) {
  const { card } = props;
  const { phase } = card.entry;
  if (isOver(card)) return <Parting {...props} />;
  switch (phase.kind) {
    case 'counting':
      return <Undo {...props} round={phase.round} />;
    case 'wordless':
      return <JustYes {...props} />;
    case 'parting':
      return <Parting {...props} />;
    default:
      return <Choices {...props} />;
  }
}

function pressWord(press: Press, isTyped: boolean, t: TFunction): string {
  switch (press) {
    case 'open':
      return t('notices.open');
    case 'openWhole':
      return t('notices.openWhole');
    case 'openChat':
      return t('notices.openChat');
    case 'signIn':
      return t('notices.action.signIn');
    case 'deny':
      return isTyped ? t('notices.action.denyWith') : t('notices.action.deny');
    default:
      return t(`notices.action.${press}`);
  }
}

function replyOf(press: Press, words: string): Reply | null {
  if (isWay(press)) return null;
  switch (press) {
    case 'allow':
    case 'deny':
    case 'keepPlanning':
      return { kind: press, note: words };
    default:
      return { kind: press };
  }
}

function Choices({ card, presses: { presses }, isConnected, acts }: CardFootProps) {
  const { t } = useTranslation();
  const { id, entry, notice } = card;
  const { phase, pages, page } = entry;
  const words = pageOf(entry).typed.trim();
  const isTyped = words !== '';
  const isOut = phase.kind === 'sending';
  const question = questionsOf(notice)[page];
  // Words for a report go out by themselves: having read it is no way to answer with them.
  const offered = presses.filter((press) => press !== 'gotIt' || !isTyped);
  // The accent is on what Return does with the words, which the field itself has when it sends
  // them, and else on what is expected.
  const main = isTyped
    ? offered.find((press) => press === 'deny' || press === 'keepPlanning')
    : notice.group !== 'finished' && offered.at(-1);
  return (
    <>
      {offered.map((press) => {
        const reply = replyOf(press, words);
        return (
          <PushButton
            key={isWay(press) ? 'way' : press}
            isPrimary={press === main}
            isBusy={isOut && phase.reply.kind === press}
            isDisabled={isOut || (reply !== null && !isConnected)}
            onPress={() => (reply ? acts.decide(id, reply) : acts.go(id))}
          >
            {pressWord(press, isTyped, t)}
          </PushButton>
        );
      })}
      {question?.isMulti && (
        <PushButton
          isPrimary
          isDisabled={!isConnected || !isGiven(pageOf(entry))}
          onPress={() => acts.submit(id, false)}
        >
          {page < pages.length - 1 ? t('notices.action.next') : t('notices.action.confirm')}
        </PushButton>
      )}
    </>
  );
}

/** For a moment the answer can still be taken back. */
function Undo({ card, acts, round }: CardFootProps & { round: number }) {
  const { t } = useTranslation();
  return (
    <PushButton icon={<Ring key={round} />} onPress={() => acts.back(card.id)}>
      {t('notices.action.undo')}
    </PushButton>
  );
}

function Ring() {
  return (
    <svg
      className={styles.ring}
      viewBox="0 0 16 16"
      style={{ '--undo': `${UNDO_MS}ms` } as CSSProperties}
      aria-hidden="true"
    >
      <circle className={styles.track} cx="8" cy="8" r="6.25" />
      <circle className={styles.left} cx="8" cy="8" r="6.25" pathLength={1} />
    </svg>
  );
}

/** Goes without the words after all, or not yet. */
function JustYes({ card: { id, notice }, presses, isConnected, acts }: CardFootProps) {
  const { t } = useTranslation();
  const isPlan = notice.body.kind === 'plan';
  const mayStill = presses.presses.includes(isPlan ? 'startPlan' : 'allow');
  const reply: Reply = isPlan ? { kind: 'startPlan' } : { kind: 'allow', note: '' };
  return (
    <>
      <PushButton onPress={() => acts.back(id)}>{t('notices.action.goBack')}</PushButton>
      {mayStill && (
        <PushButton isPrimary isDisabled={!isConnected} onPress={() => acts.decide(id, reply)}>
          {isPlan ? t('notices.action.startOnly') : t('notices.action.allowOnly')}
        </PushButton>
      )}
    </>
  );
}

/** The card goes, and the words with it unless they are taken along. */
function Parting({ card, acts }: CardFootProps) {
  const { t } = useTranslation();
  return (
    <>
      <CopyButton words={wordsOf(card.entry)} />
      <PushButton onPress={() => acts.putAway(card.id)}>{t('notices.fold')}</PushButton>
    </>
  );
}
