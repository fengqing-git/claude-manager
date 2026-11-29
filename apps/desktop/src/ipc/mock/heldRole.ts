import type { HeldTerminalSession, TerminalHandlers, TerminalSession } from '../client';
import { apiError } from '../errors';
import type {
  ChatHostDetachReason,
  ChatHostRole,
  ChatHostRoleState,
  ChatHostRoleStatus,
  StreamEvent,
  TtySize,
} from '../types';
import { LineLog, TerminalLog } from './heldLog';

/** Replayed output goes out a few pieces at a time, as it would over the wire. */
const REPLAY_PIECES = 8;
const REPLAY_PAUSE_MS = 12;

type Message = { data: Uint8Array } | { event: StreamEvent };

interface Viewer {
  handlers: TerminalHandlers;
  /** Started the program (`terminal.attach` with `host`): it hears `progress` and `ready`. */
  isOpener: boolean;
  isLive: boolean;
  isGone: boolean;
  /** What came while the replay went out; it follows the replay. */
  backlog: Message[];
}

export interface RoleClock {
  /** Runs `task` later, as the mock's timers do. */
  later(milliseconds: number, task: () => void): void;
  /** The round trip a stream takes to answer. */
  latency(): number;
}

/**
 * One role of a mock chat host: its program, what it kept of the program's output, and the one
 * window watching it. The program goes on when the window leaves; only `end` stops it.
 */
export class HeldRole {
  state: ChatHostRoleState = { kind: 'starting' };
  private isStoppedByAccount = false;
  private viewer: Viewer | null = null;
  private readonly terminalLog: TerminalLog | null;
  private readonly lineLog: LineLog | null;
  private readonly decoder = new TextDecoder();
  private readonly encoder = new TextEncoder();
  private readonly program: TerminalSession;

  constructor(
    readonly role: ChatHostRole,
    size: TtySize | null,
    open: (handlers: TerminalHandlers) => TerminalSession,
    private readonly clock: RoleClock,
    private readonly changed: () => void,
  ) {
    this.terminalLog = role === 'terminal' ? new TerminalLog(size ?? { cols: 80, rows: 24 }) : null;
    this.lineLog = role === 'bridge' ? new LineLog() : null;
    this.program = open({
      onEvent: (event) => this.programEvent(event),
      onData: (data) => this.programData(data),
    });
  }

  isRunning(): boolean {
    return this.state.kind === 'starting' || this.state.kind === 'running';
  }

  /** Whether it ended because its account stopped. */
  wentWithAccount(): boolean {
    return this.isStoppedByAccount;
  }

  status(): ChatHostRoleStatus {
    const log = this.terminalLog ?? this.lineLog;
    return {
      state: structuredClone(this.state),
      first: log?.first ?? 0,
      next: log?.next ?? 0,
      size: this.terminalLog?.size ?? null,
      hasViewer: this.viewer !== null,
    };
  }

  /** The window that started the program watches it from the start. */
  openerView(handlers: TerminalHandlers): HeldTerminalSession {
    this.takeOver();
    const viewer: Viewer = { handlers, isOpener: true, isLive: true, isGone: false, backlog: [] };
    this.viewer = viewer;
    this.changed();
    return this.handleFor(viewer);
  }

  /** A window watches again: the replay from `after`, then live output. */
  attach(handlers: TerminalHandlers, after?: number): HeldTerminalSession {
    this.takeOver();
    const viewer: Viewer = { handlers, isOpener: false, isLive: false, isGone: false, backlog: [] };
    this.viewer = viewer;
    this.changed();
    this.clock.later(this.clock.latency(), () => this.replay(viewer, after));
    return this.handleFor(viewer);
  }

  /** Ends the program, as `close` and `chatHost.end` do. */
  end(): void {
    if (!this.isRunning()) return;
    this.program.close();
    this.state = { kind: 'exited', status: { signal: 'HUP' } };
    this.changed();
  }

  /** The program ends while watched, as when the daemon stops it: the window hears it exit. */
  stop(): void {
    if (!this.isRunning()) return;
    this.programEvent({ exit: { code: 1 } });
    this.program.close();
  }

  /** The window went without a word, as on a reload: the program goes on. */
  drop(): void {
    if (!this.viewer) return;
    this.viewer.isGone = true;
    this.viewer = null;
    this.changed();
  }

  /** The background service lets the window go; the program goes on. */
  release(reason: ChatHostDetachReason): boolean {
    const viewer = this.viewer;
    if (!viewer) return false;
    this.viewer = null;
    this.changed();
    this.clock.later(0, () => {
      if (viewer.isGone) return;
      viewer.isGone = true;
      viewer.handlers.onEvent({ detached: { reason } });
    });
    return true;
  }

  /** The background service went away: its program with it, the window's stream broken. */
  kill(): void {
    const viewer = this.viewer;
    this.viewer = null;
    this.program.close();
    this.breakStream(viewer);
  }

  /** The window's connection broke: its stream with it, the program going on. */
  disconnect(): void {
    const viewer = this.viewer;
    this.viewer = null;
    if (viewer) this.changed();
    this.breakStream(viewer);
  }

  private breakStream(viewer: Viewer | null): void {
    if (viewer && !viewer.isGone) {
      viewer.isGone = true;
      viewer.handlers.onEvent({
        error: apiError('disconnected', 'the connection to the daemon was lost'),
      });
    }
  }

  private takeOver(): void {
    if (this.viewer) this.release('taken_over');
  }

  private programData(data: Uint8Array): void {
    if (this.terminalLog) this.terminalLog.write(data);
    else this.lineLog?.write(this.decoder.decode(data, { stream: true }));
    this.toViewer({ data });
  }

  private programEvent(event: StreamEvent): void {
    if ('ready' in event || 'progress' in event) {
      if ('ready' in event) {
        this.state = { kind: 'running' };
        this.changed();
      }
      // Only the window that started it hears it start; a later one would start over.
      if (this.viewer?.isOpener) this.toViewer({ event });
      return;
    }
    if ('notice' in event && event.notice.code === 'instance_stopping') {
      this.isStoppedByAccount = true;
    }
    if ('exit' in event) {
      this.state = this.isStoppedByAccount
        ? { kind: 'exited' }
        : { kind: 'exited', status: event.exit };
    } else if ('error' in event) {
      this.state = { kind: 'failed', error: event.error };
    }
    this.toViewer({ event });
    if ('exit' in event || 'error' in event) {
      this.viewer = null;
      this.changed();
    }
  }

  private toViewer(message: Message): void {
    const viewer = this.viewer;
    if (!viewer || viewer.isGone) return;
    if (viewer.isLive) deliver(viewer, message);
    else viewer.backlog.push(message);
  }

  private replay(viewer: Viewer, after: number | undefined): void {
    if (viewer.isGone) return;
    const messages: Message[] = [];
    let next = 0;
    if (this.terminalLog) {
      const kept = this.terminalLog.replay(after);
      next = this.terminalLog.next;
      messages.push({
        event: { replay: { from: kept.from, next, snapshot: kept.snapshot.byteLength } },
      });
      messages.push({ event: { resize: kept.size } });
      if (kept.snapshot.byteLength > 0) messages.push({ data: kept.snapshot });
      for (const item of kept.items) {
        messages.push('data' in item ? { data: item.data } : { event: { resize: item.size } });
      }
    } else if (this.lineLog) {
      const kept = this.lineLog.replay(after);
      next = this.lineLog.next;
      messages.push({ event: { replay: { from: kept.from, next, snapshot: 0 } } });
      for (const line of kept.lines) messages.push({ data: this.encoder.encode(line) });
    }
    this.sendPieces(viewer, messages);
  }

  private sendPieces(viewer: Viewer, messages: Message[]): void {
    if (viewer.isGone) return;
    for (const message of messages.splice(0, REPLAY_PIECES)) deliver(viewer, message);
    if (messages.length > 0) {
      this.clock.later(REPLAY_PAUSE_MS, () => this.sendPieces(viewer, messages));
      return;
    }
    // Output that came meanwhile is replayed too, in order; then the window is live.
    for (const message of viewer.backlog.splice(0)) deliver(viewer, message);
    const log = this.terminalLog ?? this.lineLog;
    deliver(viewer, { event: { live: { next: log?.next ?? 0 } } });
    viewer.isLive = true;
    if (!this.isRunning() && this.viewer === viewer) {
      // Nothing more will come: the window hears how the program ended.
      deliver(viewer, { event: endOf(this.state) });
      this.viewer = null;
      this.changed();
    }
  }

  private handleFor(viewer: Viewer): HeldTerminalSession {
    const isCurrent = () => this.viewer === viewer && !viewer.isGone;
    return {
      write: (data) => {
        if (isCurrent()) this.program.write(data);
      },
      pasteImage: (png, isStillWanted) =>
        isCurrent()
          ? this.program.pasteImage(png, isStillWanted)
          : Promise.reject(apiError('invalid_request', 'the session was left')),
      captureClipboardImage: () => this.program.captureClipboardImage(),
      resize: (cols, rows) => {
        if (!isCurrent()) return;
        this.terminalLog?.resize({ cols, rows });
        this.program.resize(cols, rows);
      },
      ack: () => {
        // The mock never produces enough output to need flow control.
      },
      close: () => {
        if (!isCurrent()) return;
        viewer.isGone = true;
        this.viewer = null;
        this.end();
      },
      detach: () => {
        if (!isCurrent()) return;
        viewer.isGone = true;
        this.viewer = null;
        this.changed();
      },
    };
  }
}

function deliver(viewer: Viewer, message: Message): void {
  if (viewer.isGone) return;
  if ('data' in message) viewer.handlers.onData(message.data);
  else viewer.handlers.onEvent(message.event);
}

function endOf(state: ChatHostRoleState): StreamEvent {
  if (state.kind === 'failed') return { error: state.error };
  if (state.kind === 'exited' && state.status) return { exit: state.status };
  return { exit: { signal: 'HUP' } };
}
