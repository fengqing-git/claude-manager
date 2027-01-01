// Where the account's own notice leads whoever Google switched off.
import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { MockAgyCase } from '@/ipc/mock/agy/cases';
import type { InstanceView } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AgyProblemNotice } from './AgyProblemNotice';

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
});

/** The account's view, with the page that is named beside the words. */
function naming(view: InstanceView, appealPage: string | undefined): InstanceView {
  const providers = view.status.providers?.map((status) =>
    status.problem?.kind === 'suspended' && appealPage
      ? { ...status, problem: { ...status.problem, appealPage } }
      : status,
  );
  return { ...view, status: { ...view.status, ...(providers ? { providers } : {}) } };
}

async function open(which: MockAgyCase, appealPage?: string) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.agy.play(2, which);
  const views = await connection.client.call('instance.list', null);
  const view = views.find(({ instance }) => instance.id === ids.personal);
  if (!view) throw new Error('an account of the preview');
  const call = vi.spyOn(connection.client, 'call');
  const shown = renderWithProviders(<AgyProblemNotice view={naming(view, appealPage)} />, {
    connection,
  });
  dispose = shown.unmount;
  const opened = () =>
    call.mock.calls.filter(([method]) => method === 'browser.open').map(([, params]) => params);
  return { ...shown, opened };
}

describe('the appeal of an account that was switched off', () => {
  const GOOGLES = 'https://antigravity.google.com/appeal';
  const NAMED = 'https://support.google.com/a?case=1';

  it.each([
    ['the page Google named', NAMED, NAMED],
    ['Google’s own page where none was named', undefined, GOOGLES],
    ['Google’s own page where somebody else’s was named', 'https://help.example.com/a', GOOGLES],
  ])('opens %s, in the account’s Chrome', async (_, named, url) => {
    const { user, opened } = await open('suspended', named);
    const appeal = await screen.findByRole('button', { name: '打開申訴網頁' });
    expect(screen.getByText(/每個帳號只能申訴一次/)).toBeVisible();
    await user.click(appeal);
    expect(opened()).toEqual([{ instance: ids.personal, url }]);
  });

  it.each([undefined, NAMED])(
    'is not offered where somebody else than Google said so: %s',
    async (named) => {
      await open('suspendedOwnAddress', named);
      expect(await screen.findByRole('button', { name: '已經恢復，再試一次' })).toBeVisible();
      expect(screen.queryByText(/Google|申訴/)).toBeNull();
    },
  );
});
