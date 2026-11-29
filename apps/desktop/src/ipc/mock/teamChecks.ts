// Project settings and review pacing in the mock daemon: each main account's projects with
// their check command (驗收指令), how often its conversations are woken for review, and
// which tasks are high-risk.
import type { Methods } from '../methods';
import type { InstanceId, TeamJob, TeamProject, TeamReviewPolicy } from '../types';
import { HOME, ids } from './fixtures';
import type { MockRuntime } from './runtime';

type CheckMethod =
  | 'team.projects'
  | 'team.setProject'
  | 'team.reviewPolicy'
  | 'team.setReviewPolicy'
  | 'team.setRisk';
type Handlers = {
  [M in CheckMethod]: (
    params: Methods[M]['params'],
  ) => Methods[M]['result'] | Promise<Methods[M]['result']>;
};

/** What the settings need of the mock's task list. */
export interface ChecksHost {
  runtime: MockRuntime;
  find(id: string): TeamJob;
  update(job: TeamJob, patch: Partial<TeamJob>): TeamJob;
}

const MAX_COMMAND_BYTES = 4096;
const TIMEOUT_MINUTES = { least: 1, most: 120, usual: 10 };
const ROUNDS = { least: 1, most: 10, usual: 3 };
const DIGEST_MINUTES = { least: 0, most: 1440, usual: 30 };
const DIGEST_TASKS = { least: 1, most: 100, usual: 5 };

export class MockChecks {
  private readonly projects = new Map<string, TeamProject>();
  private readonly policies = new Map<InstanceId, TeamReviewPolicy>();

  constructor(private readonly host: ChecksHost) {
    const folder = `${HOME}/Developer/app`;
    this.projects.set(`${ids.work}\n${folder}`, {
      instance: ids.work,
      folder,
      checkCommand: 'pnpm test && pnpm lint',
      checkTimeoutMinutes: TIMEOUT_MINUTES.usual,
    });
  }

  handlers(): Handlers {
    return {
      'team.projects': ({ instance }) => {
        const leader = this.host.runtime.findInstance(instance).instance.id;
        return [...this.projects.values()]
          .filter((project) => project.instance === leader)
          .map((project) => structuredClone(project));
      },
      'team.setProject': ({ instance, folder, checkCommand, checkTimeoutMinutes }) => {
        const leader = this.host.runtime.findInstance(instance).instance.id;
        if (!folder.startsWith('/')) {
          this.host.runtime.fail(
            'invalid_request',
            'folder is not a folder shared with the account',
          );
        }
        if (
          checkCommand !== undefined &&
          new TextEncoder().encode(checkCommand).length > MAX_COMMAND_BYTES
        ) {
          this.host.runtime.fail('invalid_request', 'the check command is longer than 4 KiB');
        }
        const key = `${leader}\n${folder}`;
        const before = this.projects.get(key) ?? {
          instance: leader,
          folder,
          checkTimeoutMinutes: TIMEOUT_MINUTES.usual,
        };
        const next: TeamProject = {
          ...before,
          checkTimeoutMinutes: this.within(
            checkTimeoutMinutes ?? before.checkTimeoutMinutes,
            TIMEOUT_MINUTES,
            'checkTimeoutMinutes',
          ),
        };
        if (checkCommand !== undefined) {
          next.checkCommand = checkCommand.trim() === '' ? undefined : checkCommand;
        }
        this.projects.set(key, next);
        return structuredClone(next);
      },
      'team.reviewPolicy': ({ instance }) =>
        structuredClone(this.policyOf(this.host.runtime.findInstance(instance).instance.id)),
      'team.setReviewPolicy': ({ instance, checkRounds, digestMinutes, digestTasks }) => {
        const leader = this.host.runtime.findInstance(instance).instance.id;
        const before = this.policyOf(leader);
        const next: TeamReviewPolicy = {
          instance: leader,
          checkRounds: this.within(checkRounds ?? before.checkRounds, ROUNDS, 'checkRounds'),
          digestMinutes: this.within(
            digestMinutes ?? before.digestMinutes,
            DIGEST_MINUTES,
            'digestMinutes',
          ),
          digestTasks: this.within(digestTasks ?? before.digestTasks, DIGEST_TASKS, 'digestTasks'),
        };
        this.policies.set(leader, next);
        return structuredClone(next);
      },
      'team.setRisk': ({ job, risk }) =>
        this.host.update(this.host.find(job), { risk: risk === 'high' ? 'high' : undefined }),
    };
  }

  private policyOf(leader: InstanceId): TeamReviewPolicy {
    return (
      this.policies.get(leader) ?? {
        instance: leader,
        checkRounds: ROUNDS.usual,
        digestMinutes: DIGEST_MINUTES.usual,
        digestTasks: DIGEST_TASKS.usual,
      }
    );
  }

  private within(value: number, range: { least: number; most: number }, name: string): number {
    if (!Number.isInteger(value) || value < range.least || value > range.most) {
      this.host.runtime.fail('invalid_request', `${name} must be ${range.least} to ${range.most}`);
    }
    return value;
  }
}
