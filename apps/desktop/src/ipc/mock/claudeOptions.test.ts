import { describe, expect, it } from 'vitest';
import { ids } from './fixtures';
import { createMockConnection } from './index';

const quiet = () => createMockConnection({ live: false, latency: 0 });

describe('Claude launch options in the mock', () => {
  it('offers the daemon’s catalog, in its order', async () => {
    const connection = quiet();
    try {
      expect(await connection.client.call('claude.launchOptions', null)).toEqual([
        {
          id: 'chrome',
          flags: ['--chrome'],
          env: [],
          decidedBy: ['--chrome', '--no-chrome'],
          isForPrintMode: true,
          isForApp: true,
          isRisky: false,
          isExperimental: false,
        },
        {
          id: 'skip-permissions',
          flags: ['--dangerously-skip-permissions'],
          env: [],
          decidedBy: [
            '--dangerously-skip-permissions',
            '--permission-mode',
            '--allow-dangerously-skip-permissions',
          ],
          isForPrintMode: true,
          isForApp: true,
          isRisky: true,
          isExperimental: false,
        },
        {
          id: 'code-mode',
          flags: [],
          env: [{ name: 'CLAUDE_CODE_EXPERIMENTAL_CODE_MODE', value: '1' }],
          decidedBy: [],
          isForPrintMode: false,
          isForApp: true,
          isRisky: false,
          isExperimental: true,
        },
        {
          id: 'fullscreen',
          flags: [],
          env: [{ name: 'CLAUDE_CODE_NO_FLICKER', value: '1' }],
          decidedBy: [],
          isForPrintMode: false,
          isForApp: false,
          isRisky: false,
          isExperimental: false,
        },
      ]);
    } finally {
      connection.dispose();
    }
  });

  it('keeps an account’s options sorted and without duplicates', async () => {
    const connection = quiet();
    try {
      const view = await connection.client.call('instance.update', {
        id: ids.research,
        patch: { claudeOptions: ['skip-permissions', 'chrome', 'chrome'] },
      });
      expect(view.instance.claudeOptions).toEqual(['chrome', 'skip-permissions']);
      const untouched = await connection.client.call('instance.update', {
        id: ids.research,
        patch: { name: 'Lab' },
      });
      expect(untouched.instance.claudeOptions).toEqual(['chrome', 'skip-permissions']);
    } finally {
      connection.dispose();
    }
  });

  it('refuses an id outside the catalog unless the account already has it', async () => {
    const connection = quiet();
    try {
      await expect(
        connection.client.call('instance.update', {
          id: ids.research,
          patch: { claudeOptions: ['chrome', 'turbo'] },
        }),
      ).rejects.toMatchObject({
        apiError: { code: 'invalid_request', params: { option: 'turbo' } },
      });
      const research = await connection.client.call('instance.get', { instance: ids.research });
      expect(research.instance.claudeOptions).toEqual([]);
    } finally {
      connection.dispose();
    }
  });

  it('starts with Work using Claude in Chrome and the others with nothing', async () => {
    const connection = quiet();
    try {
      const views = await connection.client.call('instance.list', null);
      for (const view of views) {
        expect(view.instance.claudeOptions).toEqual(
          view.instance.id === ids.work ? ['chrome'] : [],
        );
      }
    } finally {
      connection.dispose();
    }
  });
});
