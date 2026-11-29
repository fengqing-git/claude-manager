import { isWorking } from '@/features/team/jobState';
import type { TeamJob, TeamJobItem, TeamNotificationKind } from '../types';
import type { MockRuntime } from './runtime';
import type { MockTranscripts } from './teamTranscript';
import { type Flavor, followUpRun } from './transcripts/genericRun';
import { delivery, finished, type Run, started } from './transcripts/kit';
import { stepOf } from './transcripts/steps';

/** Between a run's last beat and its end. */
const END_WAIT = 1100;
/** From a message that starts the next run to the run starting. */
const START_WAIT = 450;

export interface RunHost {
  readonly runtime: MockRuntime;
  readonly transcripts: MockTranscripts;
  find(job: string): TeamJob | undefined;
  update(job: TeamJob, patch: Partial<TeamJob>): TeamJob;
  flavorOf(job: TeamJob): Flavor;
  /** News of the task for the conversation that handed it out. */
  notify(job: TeamJob, kind: TeamNotificationKind, text: string): void;
}

/** A message from the user that waits for the run under way to end. */
export interface HeldMessage {
  id: string;
  text: string;
}

interface Playing {
  run: Run;
  index: number;
  stop: () => void;
}

/**
 * The runs of the mock's tasks: each plays its beats into the transcript and moves the task's
 * latest step along, as the daemon does from the helper's output. A run that stops part-way
 * keeps the rest for when the task goes on; messages held for the end of a run start the next.
 */
export class MockRuns {
  private readonly playing = new Map<string, Playing>();
  private readonly parked = new Map<string, Run>();
  private readonly held = new Map<string, HeldMessage[]>();
  private readonly edited = new Map<string, Set<string>>();

  constructor(private readonly host: RunHost) {}

  isPlaying(job: string): boolean {
    return this.playing.has(job);
  }

  /** A run begins: the helper's program starts and takes what was given it, then the beats play. */
  start(job: TeamJob, run: Run, delivered: readonly HeldMessage[] = []): void {
    const isPlain = this.host.flavorOf(job) === 'plain';
    this.apply(job, [
      started(isPlain ? undefined : job.model, isPlain ? undefined : job.session),
      ...delivered.map((message) => delivery(message.id, 'delivered')),
    ]);
    this.play(job, run);
  }

  /** Plays `run` from its first beat; a run already playing stops without a trace. */
  play(job: TeamJob, run: Run): void {
    this.playing.get(job.id)?.stop();
    const entry: Playing = { run, index: 0, stop: () => {} };
    this.playing.set(job.id, entry);
    this.next(job.id, entry);
  }

  /** Stops the run where it is; the rest waits for the task to go on. */
  halt(job: string): void {
    const entry = this.playing.get(job);
    if (!entry) return;
    entry.stop();
    this.playing.delete(job);
    this.parked.set(job, { beats: entry.run.beats.slice(entry.index), end: entry.run.end });
  }

  /** Keeps what a task that was never played still has to do, as if it had stopped there. */
  park(job: string, run: Run): void {
    if (!this.playing.has(job)) this.parked.set(job, run);
  }

  takeParked(job: string): Run | null {
    const run = this.parked.get(job) ?? null;
    this.parked.delete(job);
    return run;
  }

  hold(job: string, message: HeldMessage): void {
    this.held.set(job, [...(this.held.get(job) ?? []), message]);
  }

  hasHeld(job: string): boolean {
    return (this.held.get(job)?.length ?? 0) > 0;
  }

  takeHeld(job: string): HeldMessage[] {
    const messages = this.held.get(job) ?? [];
    this.held.delete(job);
    return messages;
  }

  /** The task is over for good: nothing it held will reach the helper. */
  drop(job: TeamJob, reason: string): void {
    this.playing.get(job.id)?.stop();
    this.playing.delete(job.id);
    this.parked.delete(job.id);
    const failed = this.takeHeld(job.id).map((message) => delivery(message.id, 'failed', reason));
    if (failed.length > 0) this.host.transcripts.append(job.id, failed);
  }

  /**
   * The next run, with what waited for it: the messages are delivered as the helper starts,
   * and it reads the last one before going on with `rest`, or a short follow-up.
   */
  continueWith(
    job: TeamJob,
    messages: readonly HeldMessage[],
    rest: Run | null,
    text: string | null = null,
  ): void {
    if (!isWorking(job.state)) this.host.update(job, { state: 'working', note: undefined });
    else this.host.update(job, { runStartedAt: this.host.runtime.timestamp() });
    this.host.runtime.schedule(START_WAIT, () => {
      if (!isWorking(job.state)) return;
      const said = text ?? messages.at(-1)?.text ?? null;
      this.start(job, followUpRun(job, this.host.flavorOf(job), said, rest), messages);
    });
  }

  /**
   * Writes items as they happen and moves the task's latest step and changed files along; what
   * the helper writes to the main account waits for its conversation.
   */
  apply(job: TeamJob, items: readonly TeamJobItem[]): void {
    this.host.transcripts.append(job.id, items);
    const edited = this.edited.get(job.id) ?? new Set<string>();
    this.edited.set(job.id, edited);
    let step: string | null = null;
    for (const item of items) {
      step = stepOf(item, job.worktree) ?? step;
      if (item.kind === 'message' && item.from === 'helper') {
        this.host.notify(job, 'message', item.text);
      }
      if (item.kind === 'tool' && (item.name === 'Edit' || item.name === 'Write')) {
        const input = item.input as { file_path?: unknown };
        if (typeof input.file_path === 'string') edited.add(input.file_path);
      }
    }
    const patch: Partial<TeamJob> = {};
    if (step !== null && step !== job.step) patch.step = step;
    if (edited.size > (job.changedFiles ?? 0)) patch.changedFiles = edited.size;
    if (Object.keys(patch).length > 0) this.host.update(job, patch);
  }

  private next(id: string, entry: Playing): void {
    const beat = entry.run.beats[entry.index];
    entry.stop = this.host.runtime.schedule(beat?.wait ?? END_WAIT, () => {
      const job = this.host.find(id);
      if (!job || this.playing.get(id) !== entry || !isWorking(job.state)) return;
      if (!beat) {
        this.playing.delete(id);
        this.end(job, entry.run);
        return;
      }
      entry.index += 1;
      this.apply(job, beat.items);
      this.next(id, entry);
    });
  }

  /** The run's last words; messages that waited for it start the next one. */
  private end(job: TeamJob, run: Run): void {
    this.host.transcripts.append(job.id, [finished(run.end)]);
    const messages = this.takeHeld(job.id);
    if (messages.length > 0) {
      this.continueWith(job, messages, null);
      return;
    }
    this.host.update(job, {
      state: run.end.isError ? 'failed' : 'done',
      step: undefined,
      summary: run.end.summary,
      session: job.session ?? `${job.id}-session`,
    });
  }
}
