// What guest/claude-gui/notes.py answers in the mock: the shared notes folder of a group of
// sessions, in the account's Linux, made the first time it is asked for; a member is taken in
// without an answer, as there.
import { isRequestId } from './wireChecks';

/** How long the bridge takes to make or find the folder. */
const ANSWER_MS = 40;
const GROUP = /^[A-Za-z0-9][\w-]{0,127}$/;

export interface NotesCommand {
  type: string;
  requestId?: unknown;
  group?: unknown;
}

export function createNotesAnswers(session: {
  /** The account's Linux user, whose home the folder is in. */
  user: string;
  send(message: unknown): void;
  schedule(milliseconds: number, task: () => void): void;
}) {
  const root = `/home/${session.user}/.local/share/claude-manager/session-notes`;
  return {
    /** Answers a notes command; false when `command` is not one. */
    answer(command: NotesCommand): boolean {
      if (command.type === 'notes_member') return true;
      if (command.type !== 'notes_folder') return false;
      const { requestId, group } = command;
      if (!isRequestId(requestId)) return true;
      session.schedule(ANSWER_MS, () =>
        session.send(
          typeof group === 'string' && GROUP.test(group)
            ? { type: 'notes_folder', requestId, path: `${root}/${group}` }
            : { type: 'notes_failed', requestId },
        ),
      );
      return true;
    },
  };
}
