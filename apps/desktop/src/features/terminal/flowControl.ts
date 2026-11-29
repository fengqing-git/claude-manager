/** Most output handed to the terminal at once: well within one of xterm's 12 ms parse slices. */
const PIECE_BYTES = 64 * 1024;
/** Acknowledgements are batched to keep the message rate low. */
const ACK_BATCH_BYTES = 64 * 1024;

const tasks: (() => void)[] = [];
let channel: MessageChannel | null = null;

/** Runs `task` in a task of its own: a message-channel task, never a timer. */
function scheduleTask(task: () => void): void {
  if (!channel) {
    channel = new MessageChannel();
    channel.port1.onmessage = () => tasks.shift()?.();
  }
  tasks.push(task);
  channel.port2.postMessage(null);
}

/**
 * Hands terminal output to the renderer one small piece at a time and acknowledges it once
 * parsed, so the host can pause reading when the interface falls behind.
 *
 * xterm parses on timers, and when it has more queued than one 12 ms slice can parse, it
 * schedules timers from timers. WebKit throttles such chains to one timer a second in hidden
 * windows. So the renderer only ever holds one piece, small enough for a single slice, and
 * the next piece goes in from a fresh task: output keeps flowing at full speed even while
 * the window is hidden.
 */
export class FlowControl {
  /** Output not handed over yet, and tasks that wait for the output before them. */
  private readonly pending: (Uint8Array | (() => void))[] = [];
  private unparsed = 0;
  private processed = 0;
  private isRendering = false;
  private isScheduled = false;
  private isStopped = false;

  constructor(
    /** Hands data to the renderer and calls `done` when it has been parsed. */
    private readonly render: (data: Uint8Array, done: () => void) => void,
    private readonly acknowledge: (bytes: number) => void,
    private readonly schedule: (task: () => void) => void = scheduleTask,
    private readonly pieceBytes = PIECE_BYTES,
    private readonly batchBytes = ACK_BATCH_BYTES,
  ) {}

  /** Bytes received but not yet parsed. */
  get backlog(): number {
    return this.unparsed;
  }

  push(data: Uint8Array): void {
    if (this.isStopped) return;
    for (let start = 0; start < data.byteLength; start += this.pieceBytes) {
      this.pending.push(data.subarray(start, start + this.pieceBytes));
    }
    this.unparsed += data.byteLength;
    this.feed();
  }

  /**
   * Runs `task` once everything pushed before it has been parsed, and before anything pushed
   * after it: a replayed size change applies where it happened in the output.
   */
  runAfter(task: () => void): void {
    if (this.isStopped) return;
    this.pending.push(task);
    this.feed();
  }

  /** Acknowledges everything parsed so far. */
  flush(): void {
    if (this.processed === 0) return;
    const bytes = this.processed;
    this.processed = 0;
    this.acknowledge(bytes);
  }

  /** Drops what has not reached the renderer yet; nothing more goes in. */
  stop(): void {
    this.isStopped = true;
    this.pending.length = 0;
  }

  private feed(): void {
    if (this.isRendering || this.isScheduled) return;
    for (let task = this.pending[0]; typeof task === 'function'; task = this.pending[0]) {
      this.pending.shift();
      task();
      if (this.isStopped || this.isRendering || this.isScheduled) return;
    }
    if (this.pending.length === 0) return;
    this.isScheduled = true;
    this.schedule(() => {
      this.isScheduled = false;
      const piece = this.pending.shift();
      if (!piece || this.isStopped) return;
      if (typeof piece === 'function') {
        piece();
        this.feed();
        return;
      }
      this.isRendering = true;
      this.render(piece, () => {
        this.isRendering = false;
        this.unparsed -= piece.byteLength;
        this.processed += piece.byteLength;
        // Acknowledge in batches, and always once the renderer has caught up.
        if (this.processed >= this.batchBytes || typeof this.pending[0] !== 'object') {
          this.flush();
        }
        this.feed();
      });
    });
  }
}
