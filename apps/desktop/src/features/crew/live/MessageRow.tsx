import { Check, CheckCheck, CircleAlert, Clock, ImageIcon } from 'lucide-react';
import { useCallback, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenWebLink } from '@/features/accounts/browser/webLinks';
import { DotsSpinner } from '@/features/claudeChat/kit/DotsSpinner';
import { ICON_XS } from '@/features/claudeChat/kit/icons';
import { Markdown } from '@/features/claudeChat/Markdown';
import { SeveralMessages } from '@/features/claudeChat/transcript/SeveralMessages';
import { useHost } from '@/ipc/DaemonProvider';
import type { TeamImage } from '@/ipc/types';
import { plainPost } from '../board/digest';
import { PeerCard } from '../board/PeerCard';
import { pluginWho } from '../model/plugins';
import { AnsweredLine } from '../task/AnsweredLine';
import { answeredWords } from '../task/answered';
import { DecidedRow } from '../task/DecidedRow';
import { beginsAsDecided, decidedWords } from '../task/decided';
import { answerCame, peerWords } from '../task/frames';
import { apartFromAdded } from '../task/heads';
import type { Delivery, LiveOwn } from './liveModel';
import styles from './MessageRow.module.css';

const FOLD_CHARS = 900;
const FOLD_LINES = 12;

type Message = Extract<LiveOwn, { kind: 'message' }>;

function Images({ images }: { images: readonly TeamImage[] }) {
  const { t } = useTranslation();
  if (images.length === 0) return null;
  return (
    <ul
      className={styles.images}
      aria-label={t('crewLive.message.images', { count: images.length })}
    >
      {images.map((image, index) => {
        const size =
          image.width !== undefined && image.height !== undefined
            ? t('crewLive.message.imageSize', { width: image.width, height: image.height })
            : null;
        return (
          // biome-ignore lint/suspicious/noArrayIndexKey: a message's images never change.
          <li key={index} className={styles.image}>
            {image.thumbnail ? (
              <img
                src={image.thumbnail}
                alt={size ? `${t('crewLive.message.image')} ${size}` : t('crewLive.message.image')}
                width={image.width}
                height={image.height}
              />
            ) : (
              <span className={styles.chip}>
                <ImageIcon {...ICON_XS} />
                {t('crewLive.message.image')}
                {size && <span className={styles.size}>{size}</span>}
              </span>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/**
 * How far a message from the person got, in one quiet line under it. A message still waiting
 * with a reason is one the member finished before reading: it goes with the next reply.
 */
function DeliveryLine({ delivery, helper }: { delivery: Delivery; helper: string }) {
  const { t } = useTranslation();
  const { state, reason } = delivery;
  const isHeld = state === 'queued' && reason !== null;
  const icon =
    state === 'pending' ? (
      <DotsSpinner isSmall />
    ) : state === 'queued' ? (
      <Clock {...ICON_XS} />
    ) : state === 'sent' ? (
      <Check {...ICON_XS} />
    ) : state === 'delivered' ? (
      <CheckCheck {...ICON_XS} />
    ) : (
      <CircleAlert {...ICON_XS} />
    );
  return (
    <p
      className={styles.delivery}
      data-state={state}
      role={state === 'failed' ? 'alert' : undefined}
    >
      {icon}
      <span>
        {state === 'failed' && reason
          ? t('crewLive.delivery.failedBecause', { reason })
          : isHeld
            ? t('crewLive.delivery.held', { helper })
            : t(`crewLive.delivery.${state}`)}
      </span>
    </p>
  );
}

/** Who wrote: the person, 駕駛員, a plugin by its name, or Claude Manager. */
function Speaker({ message }: { message: Message }) {
  const { t } = useTranslation();
  const { from } = message;
  return (
    <p className={styles.speaker}>
      <span>
        {from === 'user'
          ? t('crewLive.message.you')
          : from === 'leader'
            ? t('crew.lead.name')
            : from === 'plugin'
              ? pluginWho(t, message.plugin)
              : 'Claude Manager'}
      </span>
    </p>
  );
}

/**
 * What someone wrote to the member, on the right under whose it is. A long one opens on request,
 * but for a decision whose command cannot be told apart from what is around it: that is read
 * whole and to the letter.
 */
export function MessageBubble({
  id,
  message,
  name,
  question,
}: {
  /** Left out inside a row that holds several messages. */
  id?: string | undefined;
  message: Message;
  name: string;
  /** What the member had asked, where the words answer it. */
  question?: string | undefined;
}) {
  const { t } = useTranslation();
  const text = useId();
  const [isWhole, setIsWhole] = useState(false);
  const host = useHost();
  const openWebLink = useOpenWebLink();
  const openLink = useCallback((url: string) => openWebLink(url), [openWebLink]);
  const copy = useCallback((code: string) => void host.copyText(code), [host]);
  const words = message.text.trim();
  const isDecision = beginsAsDecided(words);
  const isLong =
    !isDecision && (words.length > FOLD_CHARS || words.split('\n').length > FOLD_LINES);
  const isMarkdown = message.from === 'leader' && !isDecision;
  return (
    <div className={styles.message} data-from={message.from} data-item-id={id}>
      <Speaker message={message} />
      {question !== undefined && <AnsweredLine id={id} question={question} />}
      <Images images={message.images} />
      {words && (
        <div
          id={text}
          className={styles.bubble}
          data-markdown={isMarkdown || undefined}
          data-folded={(isLong && !isWhole) || undefined}
        >
          {isMarkdown ? <Markdown text={words} onLink={openLink} onCopy={copy} /> : message.text}
        </div>
      )}
      {isLong && (
        <button
          type="button"
          className={styles.more}
          aria-expanded={isWhole}
          aria-controls={text}
          onClick={() => setIsWhole((whole) => !whole)}
        >
          {isWhole ? t('crewLive.message.less') : t('crewLive.message.more')}
        </button>
      )}
      {message.delivery && <DeliveryLine delivery={message.delivery} helper={name} />}
    </div>
  );
}

/** `message` without the daemon's line that says what it answers, and what that is. */
function asAnswer(message: Message): { message: Message; question?: string } {
  const answered = answeredWords(message.text, message.from);
  if (!answered) return { message };
  return { message: { ...message, text: answered.text }, question: answered.question };
}

/**
 * A message to the member, as an agent's transcript keeps each: what 駕駛員 and the person wrote; a
 * teammate's words from the board (`helper`, a member speaking), on the member's own side as a
 * card that says whose they are, never as the person's; what came of a command, as one line.
 */
export function MessageRow({
  id,
  message,
  name,
  project,
}: {
  id: string;
  message: Message;
  name: string;
  project: string;
}) {
  const { from, text, delivery } = message;
  if (from === 'helper') {
    const digest = peerWords(text) ?? {
      posts: [plainPost(text.trim())],
      isAnswerCame: false,
      more: 0,
    };
    return <PeerCard id={id} project={project} digest={digest} />;
  }
  // How earlier versions woke it: 駕駛員's words as an agent's transcript keeps them.
  const woken = from === 'leader' ? answerCame(text) : null;
  if (woken?.rest === '') return <PeerCard id={id} project={project} digest={woken.digest} />;
  // What Claude Manager put after the person's words is not theirs.
  const apart = from === 'user' ? apartFromAdded(text) : null;
  if (apart) {
    return (
      <SeveralMessages item={id}>
        <MessageBubble {...asAnswer({ ...message, text: apart.words })} name={name} />
        <MessageBubble
          message={{ ...message, from: 'check', text: apart.added, images: [], delivery: null }}
          name={name}
        />
      </SeveralMessages>
    );
  }
  const decided = decidedWords(text, from);
  if (!decided) return <MessageBubble id={id} {...asAnswer(message)} name={name} />;
  return (
    <DecidedRow id={id} decided={decided}>
      {/* That it arrived needs no word: the member goes on. */}
      {delivery && delivery.state !== 'delivered' && (
        <DeliveryLine delivery={delivery} helper={name} />
      )}
    </DecidedRow>
  );
}
