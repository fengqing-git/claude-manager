import { describe, expect, it } from 'vitest';
import { DaemonError } from '../../errors';
import type { TeamCheckDef } from '../../types';
import { HOME } from '../fixtures';
import { createMockConnection } from '../index';
import { teamIds } from './samples';

async function failure(promise: Promise<unknown>): Promise<string> {
  try {
    await promise;
  } catch (error) {
    return error instanceof DaemonError ? error.apiError.code : 'other';
  }
  return 'none';
}

/** What a refusal says: its code and params, or `none`. */
async function refusal(promise: Promise<unknown>): Promise<unknown> {
  try {
    await promise;
  } catch (error) {
    return error instanceof DaemonError
      ? { code: error.apiError.code, ...error.apiError.params }
      : 'other';
  }
  return 'none';
}

const FOLDER = '/Users/me/Developer/app';

async function teamWithFolder() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const team = await connection.client.call('teams.create', { name: 'Checks', folders: [FOLDER] });
  const set = (change: {
    checks?: TeamCheckDef[];
    checkCommand?: string;
    checkTimeoutMinutes?: number;
  }) => connection.client.call('teams.setProject', { team: team.id, folder: FOLDER, ...change });
  return { ...connection, team, set };
}

const lint: TeamCheckDef = {
  id: 'lint',
  name: 'Lint',
  command: 'pnpm lint',
  timeoutMinutes: 5,
  when: ['task', 'merge'],
};

describe('the mock teams’ checks and review policy', () => {
  it('keeps a check command per team folder and a review policy per team', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const team = await client.call('teams.create', {
      name: 'Checks',
      folders: ['/Users/me/Developer/app'],
    });
    expect(await client.call('teams.projects', { team: team.id })).toEqual([]);
    const project = await client.call('teams.setProject', {
      team: team.id,
      folder: '/Users/me/Developer/app',
      checkCommand: ' pnpm test ',
      checkTimeoutMinutes: 15,
    });
    expect(project).toEqual({
      team: team.id,
      folder: '/Users/me/Developer/app',
      checkCommand: 'pnpm test',
      checkTimeoutMinutes: 15,
      checks: [{ id: 'default', command: 'pnpm test', timeoutMinutes: 15, when: ['task'] }],
    });
    expect(
      await failure(
        client.call('teams.setProject', { team: team.id, folder: '/Users/me/elsewhere' }),
      ),
    ).toBe('invalid_request');
    expect(
      await failure(
        client.call('teams.setProject', {
          team: team.id,
          folder: '/Users/me/Developer/app',
          checkTimeoutMinutes: 121,
        }),
      ),
    ).toBe('invalid_request');

    const policy = await client.call('teams.reviewPolicy', { team: team.id });
    expect(policy).toEqual({ team: team.id, checkRounds: 3, digestMinutes: 30, digestTasks: 5 });
    const faster = await client.call('teams.setReviewPolicy', {
      team: team.id,
      digestMinutes: 0,
    });
    expect(faster.digestMinutes).toBe(0);
    expect(
      await failure(client.call('teams.setReviewPolicy', { team: team.id, checkRounds: 11 })),
    ).toBe('invalid_request');
    expect(await failure(client.call('teams.reviewPolicy', { team: 'gzzzzz' }))).toBe('not_found');
    dispose();
  });
});

describe('the mock teams’ check lists', () => {
  it('replaces the whole list and leaves it out once empty', async () => {
    const { set, client, team, dispose } = await teamWithFolder();
    const e2e: TeamCheckDef = {
      id: 'e2e',
      command: 'just e2e',
      timeoutMinutes: 45,
      platform: 'linux',
      when: ['final'],
    };
    const project = await set({ checks: [lint, e2e] });
    expect(project.checks).toEqual([lint, e2e]);
    expect(project.checkCommand).toBeUndefined();
    expect((await client.call('teams.projects', { team: team.id }))[0]?.checks).toEqual([
      lint,
      e2e,
    ]);
    const emptied = await set({ checks: [] });
    expect('checks' in emptied).toBe(false);
    dispose();
  });

  it('names each refused row with its place and reason', async () => {
    const { set, dispose } = await teamWithFolder();
    const cases: [TeamCheckDef, string][] = [
      [{ ...lint, id: 'Lint' }, 'bad_id'],
      [{ ...lint, id: 'x'.repeat(33) }, 'bad_id'],
      [{ ...lint, id: 'default' }, 'repeated'],
      [{ ...lint, id: 'other', when: ['task', 'task'] }, 'repeated'],
      [{ ...lint, id: 'other', command: 'x'.repeat(4097) }, 'too_long'],
      [{ ...lint, id: 'other', command: '  ' }, 'too_long'],
      [{ ...lint, id: 'other', command: 'pnpm\0test' }, 'too_long'],
      [{ ...lint, id: 'other', name: 'two\nlines' }, 'bad_name'],
      [{ ...lint, id: 'other', name: 'n'.repeat(81) }, 'bad_name'],
      [{ ...lint, id: 'other', timeoutMinutes: 0 }, 'out_of_range'],
      [{ ...lint, id: 'other', timeoutMinutes: 121 }, 'out_of_range'],
      [{ ...lint, id: 'other', timeoutMinutes: 1.5 }, 'out_of_range'],
      [{ ...lint, id: 'other', when: [] }, 'no_when'],
    ];
    const first: TeamCheckDef = {
      id: 'default',
      command: 'pnpm test',
      timeoutMinutes: 10,
      when: ['task'],
    };
    for (const [check, reason] of cases) {
      expect(await refusal(set({ checks: [first, check] })), reason).toEqual({
        code: 'invalid_request',
        field: 'checks',
        index: '1',
        reason,
      });
    }
    expect(await refusal(set({ checks: [first, { ...lint, name: 'n'.repeat(80) }] }))).toBe('none');
    dispose();
  });

  it('refuses a list with the single command, and more than 16', async () => {
    const { set, dispose } = await teamWithFolder();
    expect(await refusal(set({ checks: [lint], checkCommand: 'pnpm test' }))).toEqual({
      code: 'invalid_request',
      reason: 'both',
    });
    expect(await refusal(set({ checks: [lint], checkTimeoutMinutes: 5 }))).toEqual({
      code: 'invalid_request',
      reason: 'both',
    });
    const many = Array.from({ length: 17 }, (_, index) => ({ ...lint, id: `c${index}` }));
    expect(await refusal(set({ checks: many }))).toEqual({
      code: 'invalid_request',
      field: 'checks',
      reason: 'too_long',
    });
    expect(await refusal(set({ checks: many.slice(0, 16) }))).toBe('none');
    dispose();
  });

  it('keeps the single command as the check default, both ways', async () => {
    const { set, dispose } = await teamWithFolder();
    // The list's default sets the command and its time limit.
    let project = await set({
      checks: [
        lint,
        {
          id: 'default',
          name: '單元測試',
          command: 'pnpm test',
          timeoutMinutes: 20,
          platform: 'linux',
          when: ['task', 'final'],
        },
      ],
    });
    expect(project).toMatchObject({ checkCommand: 'pnpm test', checkTimeoutMinutes: 20 });
    // The command edits that item in place, keeping its name, platform, when and place.
    project = await set({ checkCommand: ' pnpm test:all ', checkTimeoutMinutes: 30 });
    expect(project.checks).toEqual([
      lint,
      {
        id: 'default',
        name: '單元測試',
        command: 'pnpm test:all',
        timeoutMinutes: 30,
        platform: 'linux',
        when: ['task', 'final'],
      },
    ]);
    // A time limit alone follows too.
    project = await set({ checkTimeoutMinutes: 45 });
    expect(project.checks?.[1]?.timeoutMinutes).toBe(45);
    // An empty command removes the item; the others stay.
    project = await set({ checkCommand: '' });
    expect(project.checkCommand).toBeUndefined();
    expect(project.checks).toEqual([lint]);
    // A command with no default yet adds one at the end.
    project = await set({ checkCommand: 'cargo test' });
    expect(project.checks).toEqual([
      lint,
      { id: 'default', command: 'cargo test', timeoutMinutes: 45, when: ['task'] },
    ]);
    // A list without default clears the command.
    project = await set({ checks: [lint] });
    expect(project.checkCommand).toBeUndefined();
    dispose();
  });

  it('seeds the preview’s repository with five checks when live', async () => {
    const live = createMockConnection({ live: true, latency: 0 });
    const projects = await live.client.call('teams.projects', { team: teamIds.app });
    const project = projects.find((one) => one.folder === `${HOME}/Developer/claude-manager`);
    expect(project?.checks?.map((check) => check.id)).toEqual([
      'default',
      'lint',
      'unit',
      'e2e',
      'mac-build',
    ]);
    expect(project?.checks?.[0]).toEqual({
      id: 'default',
      command: 'cargo test -p cm-daemon && pnpm -C apps/desktop test',
      timeoutMinutes: 10,
      when: ['task'],
    });
    expect(project?.checks?.[4]).toMatchObject({
      platform: 'mac',
      when: ['final'],
      timeoutMinutes: 60,
    });
    expect(project?.checkCommand).toBe('cargo test -p cm-daemon && pnpm -C apps/desktop test');
    live.dispose();
    const quiet = createMockConnection({ live: false, latency: 0 });
    expect(await quiet.client.call('teams.projects', { team: teamIds.app })).toEqual([]);
    quiet.dispose();
  });
});
