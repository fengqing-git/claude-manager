import { describe, expect, it } from 'vitest';
import { CLAUDE_EXTENSION_URL } from '../browser';
import { ids } from './fixtures';
import { createMockConnection } from './index';

const quiet = (browserTestMode = false) =>
  createMockConnection({ live: false, latency: 0, browserTestMode });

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

describe('the Claude extension in the mock', () => {
  it('is installed in Work’s browser and not yet in the others', async () => {
    const connection = quiet();
    try {
      expect(
        await connection.client.call('browser.claudeExtension', { instance: 'claude1' }),
      ).toEqual({ instance: ids.work, isInstalled: true });
      expect(
        await connection.client.call('browser.claudeExtension', { instance: ids.research }),
      ).toEqual({ instance: ids.research, isInstalled: false });
    } finally {
      connection.dispose();
    }
  });

  it('gets installed once its store page shows in the account’s browser', async () => {
    const connection = quiet(true);
    const installed = async (instance: string) =>
      (await connection.client.call('browser.claudeExtension', { instance })).isInstalled;
    try {
      await connection.client.call('browser.open', {
        instance: ids.research,
        url: 'https://example.com/',
      });
      expect(await installed(ids.research)).toBe(false);
      await connection.client.call('browser.open', {
        instance: ids.research,
        url: CLAUDE_EXTENSION_URL,
      });
      expect(await installed(ids.research)).toBe(true);
      expect(await installed(ids.personal)).toBe(false);
    } finally {
      connection.dispose();
    }
  });

  it('stays missing when the page goes to Google Chrome in Linux', async () => {
    const connection = createMockConnection({ live: false, latency: 0, guestBrowser: true });
    try {
      const status = await connection.client.call('browser.open', {
        instance: ids.research,
        url: CLAUDE_EXTENSION_URL,
      });
      expect(status.state).toBe('stopped');
      expect(
        (await connection.client.call('browser.claudeExtension', { instance: ids.research }))
          .isInstalled,
      ).toBe(false);
    } finally {
      connection.dispose();
    }
  });
});
