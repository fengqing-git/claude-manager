// The turns of a chat tab's scripted session: which run, and the steps each has still to play,
// so that a stop ends whatever runs, as `$.turn.abort` does in the CLI.
import type { ChatRequests } from './chatRequests';
import type { ProgramContext } from './program';

function turnEvent(message: unknown): { kind?: unknown; turn?: unknown } | null {
  const { type, event } = (message ?? {}) as { type?: unknown; event?: unknown };
  return type === 'event' && typeof event === 'object' && event !== null
    ? (event as { kind?: unknown; turn?: unknown })
    : null;
}

export function createChatTurns(context: ProgramContext) {
  const running = new Set<string>();
  const stopped = new Set<string>();

  return {
    /** Every line the bridge sends passes here: a turn runs from its start to its end. */
    sent(message: unknown): void {
      const event = turnEvent(message);
      if (typeof event?.turn !== 'string') return;
      if (event.kind === 'turn_start') running.add(event.turn);
      else if (event.kind === 'turn_end') running.delete(event.turn);
    },

    /** Plays a step of `turn` after `milliseconds`, unless the turn was stopped by then. */
    after(turn: string, milliseconds: number, step: () => void): void {
      context.schedule(milliseconds, () => {
        if (!stopped.has(turn)) step();
      });
    },

    isRunning(turn: string): boolean {
      return running.has(turn);
    },

    /** Stops every turn that runs: their steps to come are dropped. Returns the turns stopped. */
    stop(): string[] {
      const turns = [...running];
      for (const turn of turns) {
        stopped.add(turn);
        running.delete(turn);
      }
      return turns;
    },
  };
}

export type ChatTurns = ReturnType<typeof createChatTurns>;

/** What the scripted bridge lends the modules that play its turns. */
export interface TurnSession {
  /** Starts a turn and returns its id. */
  begin(): string;
  /** The number of the turn that runs. */
  serial(): number;
  event(value: unknown): void;
  /** Plays a step of `turn` later, unless the turn was stopped by then. */
  later(turn: string, milliseconds: number, step: () => void): void;
  requests: ChatRequests;
  /** Where Claude Code asks its prompts: the terminal when a security plugin sends them past. */
  place(): 'view' | 'terminal';
  /** Where the session is. */
  cwd(): string;
}
