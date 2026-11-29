// The pipe to a tab's bridge program: started as an ordinary session, started for a chat host the
// daemon holds (`terminal.attach` with `host`), or watched again after the app came back
// (`chatHost.attach`). A held stream the daemon let go of for lagging is taken up again where it
// stopped; one another window took over is left to that window.
import type { DaemonClient, TerminalHandlers, TerminalSession } from '@/ipc/client';
import type { AttachParams } from '@/ipc/types';
import { NumberedLines } from './bridgeLines';

export type BridgeClient = Pick<DaemonClient, 'attachTerminal'> &
  Partial<Pick<DaemonClient, 'startHeldTerminal' | 'attachChatHost' | 'call'>>;

export type BridgeOpening =
  /** A new bridge; held by `host` when one is given and the client can hold it. */
  | { kind: 'start'; params: AttachParams; host: string | null }
  /** The held bridge of `host`, again, from the line after `after` (or the oldest kept). */
  | { kind: 'rejoin'; host: string; after?: number };

export interface BridgeStreamHandlers {
  /** A started session is open: the program and its `init` can go now. */
  onOpen(): void;
  /** A whole line and its number in the bridge's log; null for one too long to keep. */
  onLine(line: string | null, seq: number): void;
  /** A rejoin's replay starts at line `from`. Said once, for the first replay. */
  onReplay(from: number): void;
  /** What comes from here on is live. Said once. */
  onLive(): void;
  onEnd(kind: 'exit' | 'error'): void;
  /**
   * The window has no say in a held bridge any more, though it goes on: another window took it
   * over, or the connection broke (`disconnected`) and the bridge waits to be watched again.
   */
  onTakenOver(reason: 'taken_over' | 'disconnected'): void;
}

export interface BridgeStream {
  write(data: string): void;
  close(): void;
  /** Whether the daemon holds the bridge, so that it outlives this window. */
  readonly isHeld: boolean;
}

/** Whether the client can start a held bridge and watch it again. */
export function canHold(client: BridgeClient): boolean {
  return client.startHeldTerminal !== undefined && client.attachChatHost !== undefined;
}

export function openBridgeStream(
  client: BridgeClient,
  opening: BridgeOpening,
  handlers: BridgeStreamHandlers,
): BridgeStream {
  const host = opening.kind === 'rejoin' ? opening.host : canHold(client) ? opening.host : null;
  let session: TerminalSession | null = null;
  let generation = 0;
  let isClosed = false;
  let hasReplayed = false;
  let hasGoneLive = false;
  let last = opening.kind === 'rejoin' ? (opening.after ?? 0) : 0;

  const connect = (open: (handlers: TerminalHandlers) => TerminalSession) => {
    const mine = ++generation;
    const isMine = () => mine === generation && !isClosed;
    const lines = new NumberedLines(last);
    let opened: TerminalSession | null = null;
    opened = open({
      onData: (data) => {
        if (!isMine()) return;
        for (const entry of lines.push(data)) {
          last = entry.seq;
          handlers.onLine(entry.line, entry.seq);
        }
        opened?.ack(data.length);
      },
      onEvent: (event) => {
        if (!isMine()) return;
        if ('ready' in event) {
          // A rejoined bridge has its program already; only a start sends it.
          if (opening.kind === 'start') handlers.onOpen();
        } else if ('replay' in event) {
          lines.last = Math.max(0, event.replay.from - 1);
          last = lines.last;
          if (!hasReplayed) handlers.onReplay(event.replay.from);
          hasReplayed = true;
        } else if ('live' in event) {
          lines.last = Math.max(lines.last, event.live.next - 1);
          last = lines.last;
          if (!hasGoneLive) handlers.onLive();
          hasGoneLive = true;
        } else if ('detached' in event) {
          if (event.detached.reason === 'lagged' && host !== null && client.attachChatHost) {
            rejoin(host);
          } else {
            isClosed = true;
            handlers.onTakenOver('taken_over');
          }
        } else if ('error' in event && host !== null && event.error.code === 'disconnected') {
          // Held, the bridge outlives the connection: it is watched again once that is back.
          isClosed = true;
          handlers.onTakenOver('disconnected');
        } else if ('exit' in event || 'error' in event) {
          handlers.onEnd('exit' in event ? 'exit' : 'error');
        }
      },
    });
    session = opened;
  };

  const rejoin = (id: string) => {
    const attach = client.attachChatHost;
    if (!attach) return;
    const after = last;
    connect((taken) =>
      attach({ host: id, role: 'bridge', ...(after > 0 ? { after } : {}) }, taken),
    );
  };

  if (opening.kind === 'rejoin') {
    rejoin(opening.host);
  } else if (host !== null && client.startHeldTerminal) {
    const start = client.startHeldTerminal;
    connect((taken) => start(opening.params, { id: host, role: 'bridge' }, taken));
  } else {
    connect((taken) => client.attachTerminal(opening.params, taken));
  }

  return {
    isHeld: host !== null,
    write: (data) => session?.write(data),
    close: () => {
      if (isClosed) return;
      isClosed = true;
      session?.close();
    },
  };
}
