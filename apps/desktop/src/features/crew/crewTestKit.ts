// What the 協作 page's tests share: a quiet mock with the sample project.
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { latestMockCrew, type MockCrew } from '@/ipc/mock/crew';
import { resetTrayNews } from './chat/trayNews';

/** The app as it starts, with the sample project. */
export function crewMock(): { connection: MockConnection; crew: MockCrew } {
  resetTrayNews();
  const connection = createMockConnection({ live: false, latency: 0 });
  const crew = latestMockCrew();
  if (!crew) throw new Error('the mock made no crew');
  return { connection, crew };
}

/** The task list. */
export const findRail = () => screen.findByRole('complementary', { name: '任務' });

/** One task's conversation, at the side or in the middle. */
export const findTask = (title: string) => screen.findByRole('region', { name: `任務：${title}` });

/** The conversation with 駕駛員 on a goal. */
export const findLead = (title = '登入頁改版並補測試') =>
  screen.findByRole('region', { name: `駕駛員對話：${title}` });

/** A task's row in the list. */
export const rowOf = (rail: HTMLElement, id: string) =>
  rail.querySelector<HTMLElement>(`[data-task-open="${id}"]`);

/** Opens one of the list's groups; how a group started is remembered while a test file runs. */
export async function unfoldRail(rail: HTMLElement, group: string, user = userEvent.setup()) {
  const head = await within(rail).findByRole('button', { name: new RegExp(`^${group}，`) });
  if (head.getAttribute('aria-expanded') === 'false') await user.click(head);
}
