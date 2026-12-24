// A file a report names, opened or shown where it is: on this computer, or on the other one that a
// linked window shows.
import { screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from '../CrewPage';
import { resetChanges } from '../changes/changesStore';
import { crewMock, findTask } from '../crewTestKit';

const OPEN = { name: '打開：lockout.md' };
const SHOW = { name: '在 Finder 中顯示：lockout.md' };

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  toastQueue.clear();
  resetChanges();
  dispose?.();
  dispose = null;
});

/** A task's report, unfolded, with the file it delivered. */
async function report(isLinked: boolean) {
  const { connection, crew } = crewMock();
  crew.showOps();
  dispose = connection.dispose;
  const openInEditor = vi.spyOn(connection.host, 'openInEditor').mockResolvedValue();
  const revealInFinder = vi.spyOn(connection.host, 'revealInFinder').mockResolvedValue();
  const { user } = renderWithProviders(
    <LinkedWindowProvider value={isLinked ? mockLinkedWindow('Ada') : null}>
      <CrewPage />
    </LinkedWindowProvider>,
    { path: '/team?project=g1cmdv&task=t00006&at=middle', route: '/team', connection },
  );
  const view = within(await findTask('登入失敗次數限制'));
  await user.click(await view.findByRole('button', { name: /^做完了，還沒驗證/ }));
  return { user, view, openInEditor, revealInFinder };
}

describe('a file a report names', () => {
  it('opens in the editor, or shows in Finder, on the computer it is on', async () => {
    const { user, view, openInEditor, revealInFinder } = await report(false);
    await user.click(await view.findByRole('button', OPEN));
    expect(openInEditor).toHaveBeenCalledOnce();
    expect(revealInFinder).not.toHaveBeenCalled();
    await user.click(view.getByRole('button', SHOW));
    expect(revealInFinder).toHaveBeenCalledOnce();
    expect(screen.queryByText(/的電腦上$/)).toBeNull();
  });

  it.each([
    ['opened', OPEN],
    ['shown', SHOW],
  ])('%s from a window that shows another computer, is said to be there', async (_name, button) => {
    const { user, view, openInEditor, revealInFinder } = await report(true);
    await user.click(await view.findByRole('button', button));
    expect(await screen.findByText('這個檔案在「Ada」的電腦上')).toBeInTheDocument();
    expect(screen.getByText('請到那台電腦上開啟。')).toBeInTheDocument();
    expect(openInEditor).not.toHaveBeenCalled();
    expect(revealInFinder).not.toHaveBeenCalled();
  });
});
