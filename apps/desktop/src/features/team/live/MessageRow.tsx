import {
  ArrowRight,
  Check,
  CheckCheck,
  CircleAlert,
  Clock,
  ImageIcon,
  ScanSearch,
  ShieldCheck,
} from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { DotsSpinner } from '@/features/claudeChat/kit/DotsSpinner';
import { ICON_XS } from '@/features/claudeChat/kit/icons';
import type { InstanceView, TeamImage } from '@/ipc/types';
import { Avatar } from '@/ui/Avatar';
import { CollaboratorFace } from '../CollaboratorFace';
import type { Collaborator } from '../collaborator';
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
      aria-label={t('teamLive.message.images', { count: images.length })}
    >
      {images.map((image, index) => {
        const size =
          image.width !== undefined && image.height !== undefined
            ? t('teamLive.message.imageSize', { width: image.width, height: image.height })
            : null;
        return (
          // biome-ignore lint/suspicious/noArrayIndexKey: a message's images never change.
          <li key={index} className={styles.image}>
            {image.thumbnail ? (
              <img
                src={image.thumbnail}
                alt={size ? `${t('teamLive.message.image')} ${size}` : t('teamLive.message.image')}
                width={image.width}
                height={image.height}
              />
            ) : (
              <span className={styles.chip}>
                <ImageIcon {...ICON_XS} />
                {t('teamLive.message.image')}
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
 * with a reason is one the helper finished before reading: it goes with the next reply.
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
          ? t('teamLive.delivery.failedBecause', { reason })
          : isHeld
            ? t('teamLive.delivery.held', { helper })
            : t(`teamLive.delivery.${state}`)}
      </span>
    </p>
  );
}

/** Who wrote: you, the leader's Claude, or the helper writing back to the main account. */
function Speaker({
  from,
  leader,
  helper,
}: {
  from: Message['from'];
  leader: InstanceView | null;
  helper: Collaborator | null;
}) {
  const { t } = useTranslation();
  if (from === 'helper') {
    const name = helper?.name ?? '';
    return (
      <p className={styles.speaker}>
        {helper && <CollaboratorFace collaborator={helper} size="tiny" />}
        <span className="visually-hidden">
          {t('teamTree.message.toLeaderSpoken', { helper: name })}
        </span>
        <span className={styles.flow} aria-hidden="true">
          {name}
          <ArrowRight {...ICON_XS} />
          {t('teamLive.message.leader')}
        </span>
      </p>
    );
  }
  // A cross review sending it back, or Claude Manager's own word (an integration's check).
  if (from === 'reviewer' || from === 'check') {
    return (
      <p className={styles.speaker}>
        {from === 'reviewer' ? <ScanSearch {...ICON_XS} /> : <ShieldCheck {...ICON_XS} />}
        <span>{t(`teamsIntegration.speaker.${from}`)}</span>
      </p>
    );
  }
  const speaker =
    from === 'user'
      ? t('teamLive.message.you')
      : leader
        ? t('teamLive.message.leaderNamed', { name: leader.instance.name })
        : t('teamLive.message.leader');
  return (
    <p className={styles.speaker}>
      {from !== 'user' && leader && (
        <Avatar name={leader.instance.name} color={leader.instance.color} size="tiny" />
      )}
      <span>{speaker}</span>
    </p>
  );
}

/**
 * A message between the two sides: the task and replies from the leader's Claude and what the
 * person wrote here go to the helper, on the right; what the helper writes back to the main
 * account comes from it, on the left. Each says who it is from; a long one opens on request.
 */
export function MessageRow({
  id,
  message,
  leader,
  helper = null,
}: {
  id: string;
  message: Message;
  leader: InstanceView | null;
  helper?: Collaborator | null;
}) {
  const { t } = useTranslation();
  const text = useId();
  const [isWhole, setIsWhole] = useState(false);
  const words = message.text.trim();
  const isLong = words.length > FOLD_CHARS || words.split('\n').length > FOLD_LINES;
  return (
    <div className={styles.message} data-from={message.from} data-item-id={id}>
      <Speaker from={message.from} leader={leader} helper={helper} />
      <Images images={message.images} />
      {words && (
        <div id={text} className={styles.bubble} data-folded={(isLong && !isWhole) || undefined}>
          {message.text}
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
          {isWhole ? t('teamLive.message.less') : t('teamLive.message.more')}
        </button>
      )}
      {message.delivery && <DeliveryLine delivery={message.delivery} helper={helper?.name ?? ''} />}
    </div>
  );
}
