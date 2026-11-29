// What guest/claude-gui/history.py answers to the app in the mock: the past sessions of the
// folder, one of them read back, and an image a saved prompt held.
import { listMockSessions, readMockImage, readMockSession, readMockTitle } from './chatHistory';

/** How long the bridge takes to list the sessions, and to read one. */
const LIST_MS = 120;
const READ_MS = 220;
const IMAGE_PIECE = /.{1,524288}/g;

export interface HistoryCommand {
  type: string;
  requestId?: unknown;
  id?: unknown;
  index?: unknown;
}

export function createHistoryAnswers(session: {
  send(message: unknown): void;
  schedule(milliseconds: number, task: () => void): void;
}) {
  const { send, schedule } = session;
  return {
    /** Answers a history command; false when `command` is not one. */
    answer(command: HistoryCommand): boolean {
      const { requestId } = command;
      if (command.type === 'list_sessions') {
        schedule(LIST_MS, () =>
          send({
            type: 'history_list',
            requestId,
            sessions: listMockSessions(Date.now()),
            isPartial: false,
          }),
        );
        return true;
      }
      if (command.type === 'read_session') {
        const id = typeof command.id === 'string' ? command.id : '';
        schedule(READ_MS, () => {
          const items = readMockSession(id);
          if (!items) {
            send({ type: 'history_failed', requestId });
            return;
          }
          send({ type: 'history_chunk', requestId, items });
          send({ type: 'history_end', requestId, chunks: 1, isPartial: false });
        });
        return true;
      }
      if (command.type === 'read_title') {
        const id = typeof command.id === 'string' ? command.id : '';
        schedule(LIST_MS, () =>
          send({ type: 'session_title', requestId, id, title: readMockTitle(id), isCustom: false }),
        );
        return true;
      }
      if (command.type === 'read_image') {
        const index = typeof command.index === 'number' ? command.index : 0;
        void readMockImage(index).then((data) => {
          if (data === null) {
            send({ type: 'history_failed', requestId });
            return;
          }
          const pieces = data.match(IMAGE_PIECE) ?? [];
          for (const piece of pieces) send({ type: 'history_image_chunk', requestId, data: piece });
          send({
            type: 'history_image_end',
            requestId,
            chunks: pieces.length,
            mediaType: 'image/png',
          });
        });
        return true;
      }
      return false;
    },
  };
}
