// The plugin's `$.prompt.fill` in the mock: the view's text goes into the box of the tab's
// `claude`, and enters the session only when the app presses Enter in that terminal.
import type { MockChatSwitches } from '../chatSwitches';
import type { MockCliSession } from '../cli';
import { hasMention, isRequestId } from './wireChecks';

/** How long the plugin takes to write the box and answer. */
const ANSWER_MS = 40;
const MAX_TEXT_CHARS = 400_000;

export interface FillCommand {
  type: string;
  requestId?: unknown;
  text?: unknown;
  mode?: unknown;
}

export function createChatFill(session: {
  event(value: unknown): void;
  schedule(milliseconds: number, task: () => void): void;
  cli: MockCliSession;
  switches: MockChatSwitches;
}) {
  const { event, cli, switches } = session;
  return {
    /** Answers `fill_prompt`; false when `command` is something else. */
    answer(command: FillCommand): boolean {
      if (command.type !== 'fill_prompt') return false;
      const { requestId, text, mode } = command;
      const isValid =
        isRequestId(requestId) &&
        typeof text === 'string' &&
        text.length > 0 &&
        text.length <= MAX_TEXT_CHARS &&
        (mode === 'replace' || mode === 'append');
      if (!isValid) return true;
      session.schedule(ANSWER_MS, () => {
        const outcome =
          hasMention(text) && switches.takeFillBlock() ? 'dialog' : cli.fill(text, mode);
        const isFilled = outcome === 'filled';
        event({ kind: 'prompt_filled', requestId, isFilled, refusal: isFilled ? null : outcome });
      });
      return true;
    },
  };
}
