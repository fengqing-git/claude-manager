import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { CrewPage } from './CrewPage';
import { crewMock, findLead, findRail, findTask } from './crewTestKit';

/** Every word on screen, popovers included: an ICU argument left over shows as `{…}`. */
function expectNoPlaceholders() {
  const page = document.body.cloneNode(true) as HTMLElement;
  // What an agent wrote is its own words, not the app's.
  for (const log of page.querySelectorAll('[role="log"]')) log.remove();
  const labels = [...page.querySelectorAll('[aria-label], [title], [placeholder]')].flatMap(
    (element) => [
      element.getAttribute('aria-label') ?? '',
      element.getAttribute('title') ?? '',
      element.getAttribute('placeholder') ?? '',
    ],
  );
  expect(`${page.textContent}\n${labels.join('\n')}`).not.toMatch(/\{[a-zA-Z]+\}/);
}

function open(search: string) {
  const { connection } = crewMock();
  return renderWithProviders(<CrewPage />, {
    route: '/team',
    path: `/team?project=g1cmdv&${search}`,
    connection,
  });
}

describe('協作’s words on screen', () => {
  it('fill every argument in the conversation, the list and a task of each kind', async () => {
    const chat = open('tab=chat');
    await findLead();
    await within(await findRail()).findByText('忘記密碼流程');
    expectNoPlaceholders();
    chat.unmount();
    for (const [task, title] of [
      ['t00001', '忘記密碼流程'],
      ['t00003', '登入狀態與權杖更新'],
      ['t00006', '登入失敗次數限制'],
      ['t00007', '登入流程測試'],
    ] as const) {
      const view = open(`tab=chat&task=${task}`);
      await findTask(title);
      expectNoPlaceholders();
      view.unmount();
    }
  });

  it('fill every argument in the lineup and the project’s settings', async () => {
    const view = open('tab=lineup');
    await screen.findByRole('button', { name: /^後端，/ });
    expectNoPlaceholders();
    await view.user.click(screen.getByRole('button', { name: '專案設定' }));
    await screen.findByRole('dialog', { name: '專案設定' });
    expectNoPlaceholders();
    view.unmount();
  });
});
