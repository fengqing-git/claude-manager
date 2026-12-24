import { waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { CrewPage } from '../CrewPage';
import { crewMock, findLead, findTask } from '../crewTestKit';

/** What toasts that leave the message box free stand above. */
const boxes = vi.hoisted(() => new Set<HTMLElement>());
vi.mock('@/ui/toastFoot', async (original) => ({
  ...(await original<typeof import('@/ui/toastFoot')>()),
  keepsToastsAbove: (box: HTMLElement | null) => {
    if (!box) return;
    boxes.add(box);
    return () => void boxes.delete(box);
  },
}));
vi.mock('./HostTerminal', async (original) => ({
  ...(await original<typeof import('./HostTerminal')>()),
  HostTerminal: () => null,
}));

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  dispose?.();
  dispose = null;
});

function open(path: string) {
  const { connection } = crewMock();
  dispose = connection.dispose;
  return renderWithProviders(<CrewPage />, { path, route: '/team', connection });
}

const boxesIn = (view: HTMLElement) => [...boxes].filter((box) => view.contains(box));

describe('a toast that leaves the message box free', () => {
  it.each([
    ['駕駛員’s conversation', '/team', () => findLead()],
    ['a task’s', '/team?task=t00002', () => findTask('登入頁表單樣式')],
  ])('stands over the terminal’s own box while %s shows its terminal', async (_, path, find) => {
    const { user } = open(path);
    const view = await find();
    const field = await within(view).findByRole('textbox');
    const holdsField = () => boxesIn(view).map((box) => box.contains(field));
    await waitFor(() => expect(holdsField()).toEqual([true]));

    await user.click(within(view).getByRole('radio', { name: '終端機' }));
    const terminal = await within(view).findByRole('region', { name: /終端機$/ });
    expect(holdsField()).toEqual([false]);
    expect(terminal).toContainElement(boxesIn(view)[0] ?? null);

    await user.click(within(view).getByRole('radio', { name: '對話' }));
    expect(holdsField()).toEqual([true]);
  });
});
