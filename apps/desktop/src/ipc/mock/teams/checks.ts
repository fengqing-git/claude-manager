// Each team's projects with their check list (驗收清單, its old single command kept as the check
// `default`) and how often its 監工 is woken for review, as the daemon answers `teams.projects`,
// `teams.setProject`, `teams.reviewPolicy` and `teams.setReviewPolicy` (owner's decision 4 in
// docs/role-teams.md; the list in docs/team-dispatch.md〈任務驗收從允許清單挑〉).
import type { Methods } from '../../methods';
import type { TeamCheckDef, TeamsProject, TeamsReviewPolicy } from '../../types';
import { HOME } from '../fixtures';
import type { MockRuntime } from '../runtime';
import { teamsOf } from './index';
import { teamIds } from './samples';

type ChecksMethod =
  | 'teams.projects'
  | 'teams.setProject'
  | 'teams.reviewPolicy'
  | 'teams.setReviewPolicy';
type Handlers = {
  [M in ChecksMethod]: (
    params: Methods[M]['params'],
  ) => Methods[M]['result'] | Promise<Methods[M]['result']>;
};

const MAX_COMMAND_BYTES = 4096;
const MAX_PROJECT_CHECKS = 16;
const MAX_CHECK_NAME_CHARS = 80;
const DEFAULT_CHECK_ID = 'default';
const TIMEOUT_MINUTES = { least: 1, most: 120, usual: 10 };
const ROUNDS = { least: 1, most: 10, usual: 3 };
const DIGEST_MINUTES = { least: 0, most: 1440, usual: 30 };
const DIGEST_TASKS = { least: 1, most: 100, usual: 5 };

export class MockTeamsChecks {
  private readonly projects = new Map<string, TeamsProject>();
  private readonly policies = new Map<string, TeamsReviewPolicy>();

  constructor(private readonly runtime: MockRuntime) {
    if (runtime.options.live) this.seedSamples();
  }

  handlers(): Handlers {
    return {
      'teams.projects': ({ team }) => {
        this.folders(team);
        return [...this.projects.values()]
          .filter((project) => project.team === team)
          .map((project) => structuredClone(project));
      },
      'teams.setProject': ({ team, folder, checkCommand, checkTimeoutMinutes, checks }) => {
        const folders = this.folders(team);
        if (!folders.some((root) => folder === root || folder.startsWith(`${root}/`))) {
          this.runtime.fail('invalid_request', 'the folder is not in one of the team’s folders');
        }
        const key = `${team}\n${folder}`;
        const before = this.projects.get(key) ?? {
          team,
          folder,
          checkTimeoutMinutes: TIMEOUT_MINUTES.usual,
        };
        const next =
          checks === undefined
            ? this.withCommand(before, checkCommand, checkTimeoutMinutes)
            : this.withList(
                before,
                checks,
                checkCommand !== undefined || checkTimeoutMinutes !== undefined,
              );
        this.projects.set(key, next);
        return structuredClone(next);
      },
      'teams.reviewPolicy': ({ team }) => {
        this.folders(team);
        return structuredClone(this.policyOf(team));
      },
      'teams.setReviewPolicy': ({ team, checkRounds, digestMinutes, digestTasks }) => {
        this.folders(team);
        const before = this.policyOf(team);
        const next: TeamsReviewPolicy = {
          team,
          checkRounds: this.within(checkRounds ?? before.checkRounds, ROUNDS, 'checkRounds'),
          digestMinutes: this.within(
            digestMinutes ?? before.digestMinutes,
            DIGEST_MINUTES,
            'digestMinutes',
          ),
          digestTasks: this.within(digestTasks ?? before.digestTasks, DIGEST_TASKS, 'digestTasks'),
        };
        this.policies.set(team, next);
        return structuredClone(next);
      },
    };
  }

  /**
   * The old single command: it is the check `default`, so its command and time limit change
   * there too, keeping its name, platform, `when` and place; an empty command removes it.
   */
  private withCommand(
    before: TeamsProject,
    checkCommand: string | undefined,
    checkTimeoutMinutes: number | undefined,
  ): TeamsProject {
    if (
      checkCommand !== undefined &&
      new TextEncoder().encode(checkCommand).length > MAX_COMMAND_BYTES
    ) {
      this.runtime.fail('invalid_request', 'the check command is longer than 4 KiB');
    }
    const next: TeamsProject = {
      ...before,
      checkTimeoutMinutes: this.within(
        checkTimeoutMinutes ?? before.checkTimeoutMinutes,
        TIMEOUT_MINUTES,
        'checkTimeoutMinutes',
      ),
    };
    if (checkCommand !== undefined) {
      next.checkCommand = checkCommand.trim() === '' ? undefined : checkCommand.trim();
    }
    let list = [...(before.checks ?? [])];
    const at = list.findIndex((check) => check.id === DEFAULT_CHECK_ID);
    if (next.checkCommand === undefined) {
      if (checkCommand !== undefined) list = list.filter((check) => check.id !== DEFAULT_CHECK_ID);
    } else if (at >= 0) {
      list = list.map((check, index) =>
        index === at
          ? {
              ...check,
              command: next.checkCommand ?? check.command,
              timeoutMinutes: next.checkTimeoutMinutes,
            }
          : check,
      );
    } else if (checkCommand !== undefined) {
      list.push({
        id: DEFAULT_CHECK_ID,
        command: next.checkCommand,
        timeoutMinutes: next.checkTimeoutMinutes,
        when: ['task'],
      });
    }
    return withChecks(next, list);
  }

  /**
   * The whole list replaced, as the daemon checks it: never with the single command, at most 16,
   * and each row's first problem named with its place. The single command follows `default`.
   */
  private withList(
    before: TeamsProject,
    checks: TeamCheckDef[],
    withCommand: boolean,
  ): TeamsProject {
    if (withCommand) {
      this.runtime.fail('invalid_request', 'checks may not come with checkCommand', {
        reason: 'both',
      });
    }
    if (checks.length > MAX_PROJECT_CHECKS) {
      this.runtime.fail('invalid_request', `a project has at most ${MAX_PROJECT_CHECKS} checks`, {
        field: 'checks',
        reason: 'too_long',
      });
    }
    checks.forEach((check, index) => {
      const reason = rowProblem(
        check,
        checks.slice(0, index).map((other) => other.id),
      );
      if (reason) {
        this.runtime.fail('invalid_request', `check ${index} is not valid (${reason})`, {
          field: 'checks',
          index: String(index),
          reason,
        });
      }
    });
    const list = checks.map(({ id, name, command, timeoutMinutes, platform, when }) => ({
      id,
      ...(name === undefined ? {} : { name }),
      command,
      timeoutMinutes,
      ...(platform === undefined ? {} : { platform }),
      when,
    }));
    const first = list.find((check) => check.id === DEFAULT_CHECK_ID);
    const next: TeamsProject = { ...before };
    if (first) {
      next.checkCommand = first.command;
      next.checkTimeoutMinutes = first.timeoutMinutes;
    } else {
      delete next.checkCommand;
    }
    return withChecks(next, list);
  }

  /** The browser preview's list for the app's own repository, as the integration samples name it. */
  /** The team's projects as kept, for the other mocks (no checks of the team's folders). */
  projectsOf(team: string): TeamsProject[] {
    return [...this.projects.values()].filter((project) => project.team === team);
  }

  /** The preview's repository with its check list, which a quiet mock leaves out. */
  seedSamples(): void {
    const folder = `${HOME}/Developer/claude-manager`;
    const checks = sampleChecks();
    const first = checks.find((check) => check.id === DEFAULT_CHECK_ID);
    this.projects.set(`${teamIds.app}\n${folder}`, {
      team: teamIds.app,
      folder,
      checkCommand: first?.command,
      checkTimeoutMinutes: first?.timeoutMinutes ?? TIMEOUT_MINUTES.usual,
      checks,
    });
  }

  /** The team's folders; `not_found` for a team that does not exist. */
  private folders(team: string): string[] {
    const found = teamsOf(this.runtime)
      .handlers()
      ['teams.list']()
      .find((one) => one.id === team);
    return found?.folders ?? this.runtime.fail('not_found', `team ${team} was not found`);
  }

  private policyOf(team: string): TeamsReviewPolicy {
    return (
      this.policies.get(team) ?? {
        team,
        checkRounds: ROUNDS.usual,
        digestMinutes: DIGEST_MINUTES.usual,
        digestTasks: DIGEST_TASKS.usual,
      }
    );
  }

  private within(value: number, range: { least: number; most: number }, name: string): number {
    if (!Number.isInteger(value) || value < range.least || value > range.most) {
      this.runtime.fail('invalid_request', `${name} must be ${range.least} to ${range.most}`);
    }
    return value;
  }
}

/** The project with its list, left out when empty as the daemon does. */
function withChecks(project: TeamsProject, checks: TeamCheckDef[]): TeamsProject {
  const next = { ...project };
  if (checks.length > 0) next.checks = checks;
  else delete next.checks;
  return next;
}

/**
 * A row's first problem, by the daemon's reasons. The design names none for an empty command or
 * one with NUL; the mock says `too_long` for both.
 */
function rowProblem(check: TeamCheckDef, earlierIds: readonly string[]): string | null {
  if (!/^[a-z0-9_-]{1,32}$/.test(check.id)) return 'bad_id';
  if (earlierIds.includes(check.id)) return 'repeated';
  if (
    check.name !== undefined &&
    (/[\r\n]/.test(check.name) || Array.from(check.name).length > MAX_CHECK_NAME_CHARS)
  ) {
    return 'bad_name';
  }
  const bytes = new TextEncoder().encode(check.command).length;
  if (check.command.trim() === '' || bytes > MAX_COMMAND_BYTES || check.command.includes('\0')) {
    return 'too_long';
  }
  if (
    !Number.isInteger(check.timeoutMinutes) ||
    check.timeoutMinutes < TIMEOUT_MINUTES.least ||
    check.timeoutMinutes > TIMEOUT_MINUTES.most
  ) {
    return 'out_of_range';
  }
  if (check.when.length === 0) return 'no_when';
  if (new Set(check.when).size !== check.when.length) return 'repeated';
  return null;
}

/** The checks the browser preview's integration samples refer to, by these ids. */
export function sampleChecks(): TeamCheckDef[] {
  return [
    {
      id: DEFAULT_CHECK_ID,
      command: 'cargo test -p cm-daemon && pnpm -C apps/desktop test',
      timeoutMinutes: 10,
      when: ['task'],
    },
    {
      id: 'lint',
      name: 'Lint 與型別檢查',
      command:
        'cargo clippy --workspace --all-targets -- -D warnings && pnpm -C apps/desktop typecheck',
      timeoutMinutes: 15,
      when: ['task', 'merge'],
    },
    {
      id: 'unit',
      name: '單元測試',
      command: 'cargo test --workspace',
      timeoutMinutes: 20,
      when: ['task'],
    },
    {
      id: 'e2e',
      name: '端對端測試',
      command: 'just e2e',
      timeoutMinutes: 45,
      platform: 'linux',
      when: ['final'],
    },
    {
      id: 'mac-build',
      name: 'Mac 版建置',
      command: './release.sh --build-only mac',
      timeoutMinutes: 60,
      platform: 'mac',
      when: ['final'],
    },
  ];
}

const kept = new WeakMap<MockRuntime, MockTeamsChecks>();

export function teamsChecksOf(runtime: MockRuntime): MockTeamsChecks {
  let checks = kept.get(runtime);
  if (!checks) {
    checks = new MockTeamsChecks(runtime);
    kept.set(runtime, checks);
  }
  return checks;
}
