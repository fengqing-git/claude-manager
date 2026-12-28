import { UserMessage } from '@/features/claudeChat/transcript/RowView';
import type { Row } from '@/features/claudeChat/transcript/rows';
import { SeveralMessages } from '@/features/claudeChat/transcript/SeveralMessages';
import { useHost } from '@/ipc/DaemonProvider';
import { PeerCard } from '../board/PeerCard';
import { MessageBubble } from '../live/MessageRow';
import { AnsweredMessage } from './AnsweredLine';
import { DecidedRow } from './DecidedRow';
import type { Said } from './frames';

const FROM = { lead: 'leader', plugin: 'plugin', board: 'check' } as const;

type UserRow = Extract<Row, { kind: 'user' }>;

const hasPictures = (row: UserRow): boolean =>
  row.images.length > 0 || row.pastImages !== undefined || row.savedImages !== undefined;

const withoutPictures = (row: UserRow): UserRow => {
  const { pastImages: _past, savedImages: _saved, ...rest } = row;
  return { ...rest, images: [] };
};

/** Whether any of it is the person's. */
const isOwn = (said: Said): boolean =>
  said.kind === 'own' || ('after' in said && said.after.some(isOwn));

/**
 * A message to a member, drawn as whose it is: a teammate's as a card, 駕駛員's and a plugin's as a
 * bubble under their name, what came of a command as one line; an answer under what it answers. The
 * messages that went in as one with it follow under it, each as it would show alone.
 */
export function TaskMessage({
  row,
  said,
  chatKey,
  name,
  project,
  isPart = false,
}: {
  /** The row of the conversation it is in. */
  row: UserRow;
  said: Said;
  chatKey: string;
  /** Who does the task. */
  name: string;
  project: string;
  /** One of several in the row, which is named for find as a whole. */
  isPart?: boolean;
}) {
  const host = useHost();
  const id = isPart ? undefined : row.id;
  if ('after' in said && said.after.length > 0) {
    const parts = [{ ...said, after: [] }, ...said.after];
    // The row does not say which of the person's messages has its pictures: the first shows them.
    const pictured = parts.findIndex(isOwn);
    return (
      <SeveralMessages item={row.id} isPart={isPart}>
        {parts.map((one, at) => (
          <TaskMessage
            // biome-ignore lint/suspicious/noArrayIndexKey: a row's messages never change.
            key={at}
            row={at === pictured ? row : withoutPictures(row)}
            said={one}
            chatKey={chatKey}
            name={name}
            project={project}
            isPart
          />
        ))}
      </SeveralMessages>
    );
  }
  switch (said.kind) {
    case 'peer':
      return <PeerCard id={id} project={project} digest={said.digest} />;
    case 'own': {
      // The row does not say that a picture came without words.
      if (said.text === '' && !hasPictures(row)) return null;
      const { question } = said;
      const message = (
        <UserMessage
          tabId={chatKey}
          row={{ ...row, text: said.text }}
          copy={(text) => void host.copyText(text)}
          isPart={isPart || question !== undefined}
        />
      );
      if (question === undefined) return message;
      return (
        <AnsweredMessage id={id} question={question}>
          {message}
        </AnsweredMessage>
      );
    }
    case 'decided':
      return <DecidedRow id={id} decided={said.decided} />;
    default:
      return (
        <MessageBubble
          id={id}
          name={name}
          question={said.kind === 'plugin' ? undefined : said.question}
          message={{
            kind: 'message',
            from: FROM[said.kind],
            ...(said.kind === 'plugin' ? { plugin: said.plugin } : {}),
            text: said.text,
            images: [],
            delivery: null,
          }}
        />
      );
  }
}
