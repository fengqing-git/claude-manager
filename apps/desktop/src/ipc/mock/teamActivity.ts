import { isWorking } from '@/features/team/jobState';
import type { Methods } from '../methods';
import type { TeamInput, TeamJob, TeamNotificationKind } from '../types';
import type { MockRuntime } from './runtime';
import type { MockAgents } from './teamAgents';
import { MockRuns } from './teamRuns';
import { MockSteering } from './teamSteer';
import { MockTranscripts } from './teamTranscript';
import { type Flavor, STEPS, stepsRun, wrapUpRun } from './transcripts/genericRun';
import { fromLeader, fromUser, type Run } from './transcripts/kit';
import { transcriptFor } from './transcripts/scripted';

/** From the end of the step under way to the run stopping. */
const PAUSE_MS = 1200;
/** From a pause with messages waiting to the run that carries them. */
const RESUME_MS = 350;
/** What a resume without new words says, as the daemon sends it. */
const RESUME_TEXT = '繼續剛才的任務';

export interface ActivityHost {
  readonly runtime: MockRuntime;
  readonly agents: MockAgents;
  find(job: string): TeamJob;
  lookup(job: string): TeamJob | undefined;
  update(job: TeamJob, patch: Partial<TeamJob>): TeamJob;
  notify(job: TeamJob, kind: TeamNotificationKind, text: string): void;
}

type ActivityMethod = 'team.transcript' | 'team.addImage' | 'team.steer';
type Handlers = {
  [M in ActivityMethod]: (
    params: Methods[M]['params'],
  ) => Methods[M]['result'] | Promise<Methods[M]['result']>;
};

/**
 * What tasks do while they run, as the daemon follows it: each task's transcript, the runs that
 * add to it, and the messages the user sends meanwhile. The team calls in on every change of
 * state, so the transcript tells the same story as the task.
 */
export class MockTeamActivity {
  readonly transcripts: MockTranscripts;
  readonly runs: MockRuns;
  private readonly steering: MockSteering;

  constructor(private readonly host: ActivityHost) {
    const { runtime } = host;
    this.transcripts = new MockTranscripts(runtime, (id) => this.inputOf(host.find(id)));
    this.runs = new MockRuns({
      runtime,
      transcripts: this.transcripts,
      find: (id) => host.lookup(id),
      update: (job, patch) => host.update(job, patch),
      flavorOf: (job) => this.flavorOf(job),
      notify: (job, kind, text) => host.notify(job, kind, text),
    });
    this.steering = new MockSteering({
      runtime,
      transcripts: this.transcripts,
      runs: this.runs,
      find: (id) => this.ensure(host.find(id)),
      inputOf: (job) => this.inputOf(job),
      flavorOf: (job) => this.flavorOf(job),
      interrupt: (job) => this.stopAtStep(job),
      keepRunning: (job) => this.keepRunning(job),
    });
  }

  handlers(): Handlers {
    return {
      'team.transcript': (query) => {
        this.ensure(this.host.find(query.job));
        return this.transcripts.page(query);
      },
      ...this.steering.handlers(),
    };
  }

  /** How a message reaches the helper: Claude Code reads it as it works; the others can't. */
  inputOf(job: TeamJob): TeamInput {
    const kind = job.agent ? this.host.agents.kindOf(job.agent) : undefined;
    return {
      isLive: Boolean(job.helper) || kind === 'claude_code',
      canContinue:
        !job.cleaned &&
        job.state !== 'cancelled' &&
        (Boolean(job.session) || this.flavorOf(job) === 'plain'),
    };
  }

  flavorOf(job: TeamJob): Flavor {
    if (job.helper || !job.agent) return 'claude';
    const kind = this.host.agents.kindOf(job.agent);
    if (kind === 'codex') return 'codex';
    return kind === 'custom' || kind === 'cli' ? 'plain' : 'claude';
  }

  /** Writes what the task did before anyone asked, the first time it is needed. */
  ensure(job: TeamJob): TeamJob {
    if (this.transcripts.has(job.id)) return job;
    const { past, ahead } = transcriptFor(job, this.flavorOf(job));
    const from = Date.parse(job.runStartedAt ?? job.createdAt);
    const to = isWorking(job.state)
      ? this.host.runtime.now() - 1500
      : Date.parse(job.runEndedAt ?? job.updatedAt);
    this.transcripts.seed(job.id, past, from, Math.max(from, to));
    if (ahead && isWorking(job.state)) this.runs.park(job.id, ahead);
    return job;
  }

  /** The live preview's scripted tasks go on from where their scripts are. */
  playAll(jobs: readonly TeamJob[]): void {
    for (const job of jobs) {
      if (!isWorking(job.state)) continue;
      this.ensure(job);
      const ahead = this.runs.takeParked(job.id);
      if (ahead) this.runs.play(job, ahead);
    }
  }

  /** A task was handed over: the leader's words wait for the helper to start. */
  handedOver(job: TeamJob, task: string): void {
    this.transcripts.append(job.id, [fromLeader(task)]);
  }

  /** The helper started on a task just handed over: `run`, or the usual short steps. */
  begin(job: TeamJob, run: Run = stepsRun(job)): void {
    this.ensure(job);
    this.runs.start(job, run);
  }

  /**
   * Stops the run when its step ends: a pause the person asked for keeps `note`; messages
   * waiting for the run then start the next one, as an interruption does.
   */
  stopAtStep(job: TeamJob, note?: (job: TeamJob) => string | undefined): TeamJob {
    this.ensure(job);
    this.runs.halt(job.id);
    if (job.state === 'pausing') return structuredClone(job);
    const pausing = this.host.update(job, { state: 'pausing' });
    this.host.runtime.schedule(PAUSE_MS, () => {
      if (job.state !== 'pausing') return;
      const said = note?.(job);
      this.host.update(job, { state: 'paused', note: said, noteKind: said ? 'paused' : undefined });
      if (!this.runs.hasHeld(job.id)) return;
      this.host.runtime.schedule(RESUME_MS, () => {
        if (job.state !== 'paused') return;
        this.runs.continueWith(job, this.runs.takeHeld(job.id), this.runs.takeParked(job.id));
      });
    });
    return pausing;
  }

  resume(job: TeamJob): TeamJob {
    this.ensure(job);
    this.transcripts.append(job.id, [fromUser(RESUME_TEXT)]);
    const rest =
      this.runs.takeParked(job.id) ??
      (this.flavorOf(job) === 'claude'
        ? stepsRun(job, Math.max(0, STEPS.indexOf(job.step ?? '')))
        : null);
    this.runs.continueWith(job, this.runs.takeHeld(job.id), rest, null);
    return structuredClone(job);
  }

  reply(job: TeamJob, message: string): TeamJob {
    this.ensure(job);
    this.transcripts.append(job.id, [fromUser(message)]);
    this.runs.continueWith(job, this.runs.takeHeld(job.id), this.runs.takeParked(job.id), message);
    return structuredClone(job);
  }

  /** Over for good: what waited for the helper will never reach it. */
  close(job: TeamJob, reason: string): void {
    this.ensure(job);
    this.runs.drop(job, reason);
  }

  /** A run under way that nothing plays (the quiet mock) still has to end for what waits. */
  private keepRunning(job: TeamJob): void {
    if (this.runs.isPlaying(job.id)) return;
    const rest = this.runs.takeParked(job.id) ?? wrapUpRun(job, this.flavorOf(job));
    if (job.state === 'starting') {
      this.host.update(job, { state: 'working' });
      this.runs.start(job, rest);
    } else this.runs.play(job, rest);
  }
}
