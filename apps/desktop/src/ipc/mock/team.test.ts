import { describe, expect, it } from 'vitest';
import { DaemonError } from '../errors';
import { ids } from './fixtures';
import { createMockConnection } from './index';

async function failure(promise: Promise<unknown>): Promise<string> {
  try {
    await promise;
  } catch (error) {
    return error instanceof DaemonError ? error.apiError.code : 'other';
  }
  return 'none';
}

describe('the mock team', () => {
  it('refuses a list that names the account itself or nobody it knows', async () => {
    const { client, dispose } = createMockConnection({
      live: false,
      latency: 0,
      oldCollaboration: true,
    });
    const call = (helpers: string[]) =>
      client.call('team.set', { instance: ids.personal, enabled: true, helpers, agents: [] });
    expect(await failure(call([ids.personal]))).toBe('invalid_request');
    expect(await failure(call(['0192f7a0-0001-7000-8000-00000000ffff']))).toBe('invalid_request');
    expect(await call([ids.work])).toEqual({
      instance: ids.personal,
      enabled: true,
      helpers: [ids.work],
      agents: [],
      factoryRunning: true,
    });
    expect(await client.call('team.get', { instance: 'claude2' })).toMatchObject({
      helpers: [ids.work],
    });
    dispose();
  });

  it('keeps an account’s 協作 from turning on again once tasks are handed out in teams', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const on = client.call('team.set', {
      instance: ids.personal,
      enabled: true,
      helpers: [ids.work],
      agents: [],
    });
    await expect(on).rejects.toMatchObject({
      apiError: { code: 'invalid_request', params: { reason: 'handed_out_in_team' } },
    });
    // One already on may still change whom it finishes its old tasks with.
    const work = await client.call('team.get', { instance: ids.work });
    const kept = await client.call('team.set', {
      instance: ids.work,
      enabled: true,
      helpers: [ids.personal],
      agents: work.agents,
    });
    expect(kept).toMatchObject({ enabled: true, helpers: [ids.personal] });
    dispose();
  });

  it('pauses at the end of a step, resumes, and refuses what the state does not allow', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    expect((await client.call('team.pause', { job: 't7k2a' })).state).toBe('pausing');
    expect(await failure(client.call('team.resume', { job: 't7k2a' }))).toBe('invalid_request');
    expect((await client.call('team.resume', { job: 't9m4c' })).state).toBe('working');
    expect((await client.call('team.cancel', { job: 't9m4c' })).state).toBe('cancelled');
    expect(await failure(client.call('team.cancel', { job: 't9m4c' }))).toBe('invalid_request');
    expect(await failure(client.call('team.pause', { job: 'tzzz' }))).toBe('not_found');
    dispose();
  });
});
