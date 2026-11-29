// What the main account's conversations should hear of their tasks, as the daemon keeps it:
// a task's conversation is named once (`team.adopt`), every notification of a task waits until
// the app delivers or dismisses it (`team.notified`), and the whole list goes out as
// `team.notifications` whenever it changes.
import type { Methods } from '../methods';
import type { InstanceId, TeamJob, TeamNotification, TeamNotificationKind } from '../types';
import type { MockRuntime } from './runtime';

const MAX_KEPT = 500;
const MAX_TEXT_CHARS = 4000;
const CONVERSATION_ID = /^[A-Za-z0-9_-]{1,128}$/;
const STATE_KINDS: ReadonlySet<TeamNotificationKind> = new Set([
  'finished',
  'failed',
  'paused',
  'cancelled',
]);

export interface NoticeHost {
  readonly runtime: MockRuntime;
  lookup(job: string): TeamJob | undefined;
  update(job: TeamJob, patch: Partial<TeamJob>): TeamJob;
}

/** One kept notification; the task's name, helper and conversation are read when listed. */
export interface KeptNotice {
  job: string;
  leader: InstanceId;
  kind: TeamNotificationKind;
  text: string;
  createdAt: string;
}

type NoticeMethod = 'team.adopt' | 'team.notifications' | 'team.notified';
type Handlers = {
  [M in NoticeMethod]: (params: Methods[M]['params']) => Methods[M]['result'];
};

export class MockNotices {
  private kept: (KeptNotice & { id: number })[] = [];
  private next = 1;

  constructor(private readonly host: NoticeHost) {}

  handlers(): Handlers {
    return {
      'team.adopt': ({ job, instance, conversation }) => this.adopt(job, instance, conversation),
      'team.notifications': () => this.list(),
      'team.notified': ({ ids }) => {
        const gone = new Set(ids);
        const before = this.kept.length;
        this.kept = this.kept.filter((notice) => !gone.has(notice.id));
        if (this.kept.length !== before) this.publish();
        return null;
      },
    };
  }

  /** What was waiting before anyone looked; nothing is sent. */
  seed(notices: readonly KeptNotice[]): void {
    for (const notice of notices) this.keep(notice);
  }

  /** News of a task for its conversation, kept and told to every window. */
  add(job: TeamJob, kind: TeamNotificationKind, text: string): void {
    this.keep({
      job: job.id,
      leader: job.leader,
      kind,
      text,
      createdAt: this.host.runtime.timestamp(),
    });
    this.publish();
  }

  /** The leader's Claude asked how the task stands: only its helper's messages still wait. */
  learned(job: string): void {
    this.drop((notice) => notice.job === job && STATE_KINDS.has(notice.kind));
  }

  /** A task deleted takes what waited for it along. */
  forget(job: string): void {
    this.drop((notice) => notice.job === job);
  }

  /** Every notification waiting, oldest first, for tasks that are still there. */
  list(): TeamNotification[] {
    return this.kept.flatMap(({ id, job: jobId, leader, kind, text, createdAt }) => {
      const job = this.host.lookup(jobId);
      if (!job) return [];
      return [
        {
          id,
          job: jobId,
          leader,
          ...(job.conversation ? { conversation: job.conversation } : {}),
          kind,
          helper: job.helperName,
          title: job.title,
          text,
          createdAt,
        },
      ];
    });
  }

  private adopt(id: string, instance: string, conversation: string): TeamJob {
    const { runtime } = this.host;
    if (!CONVERSATION_ID.test(conversation)) {
      runtime.fail('invalid_request', 'the conversation id is not valid');
    }
    const leader = runtime.findInstance(instance).instance.id;
    const job = this.host.lookup(id);
    if (!job || job.leader !== leader) {
      return runtime.fail('not_found', `task ${id} was not found`, { reference: id });
    }
    // The first conversation named stays: a fork of it later shows the same call.
    if (job.conversation) return structuredClone(job);
    const adopted = this.host.update(job, { conversation });
    if (this.kept.some((notice) => notice.job === id)) this.publish();
    return adopted;
  }

  private keep(notice: KeptNotice): void {
    this.kept.push({ ...notice, text: notice.text.slice(0, MAX_TEXT_CHARS), id: this.next++ });
    if (this.kept.length > MAX_KEPT) this.kept.splice(0, this.kept.length - MAX_KEPT);
  }

  private drop(matches: (notice: KeptNotice) => boolean): void {
    const before = this.kept.length;
    this.kept = this.kept.filter((notice) => !matches(notice));
    if (this.kept.length !== before) this.publish();
  }

  private publish(): void {
    this.host.runtime.emit({ event: 'team.notifications', data: this.list() });
  }
}
