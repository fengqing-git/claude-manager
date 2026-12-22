import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { MOCK_NEWER_MODELS } from '@/ipc/mock/claudeModels';
import { crewIds } from '@/ipc/mock/crew/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LineupTab } from '../LineupTab';
import { crewMock, findCard, memberOf, resetCrew, useSampleProject } from '../testKit';

function Tab() {
  const project = useSampleProject();
  return project ? <LineupTab project={project} /> : null;
}

/** The settings of a card an account does, which runs `opus` at `max`. */
async function openCard() {
  const { connection } = crewMock();
  const view = renderWithProviders(<Tab />, { connection, path: '/team', route: '/team' });
  await view.user.click(await findCard('介面設計'));
  const box = await screen.findByRole('dialog', { name: '「介面設計」的設定' });
  return { ...view, connection, box };
}

const control = (box: HTMLElement, name: RegExp) => within(box).findByRole('button', { name });
const optionNames = async () => {
  const list = await screen.findByRole('listbox');
  return within(list)
    .getAllByRole('option')
    .map((option) => option.textContent);
};

afterEach(resetCrew);

describe('the models of a card an account does', () => {
  it('are those its Claude Code offers, the earlier ones in a part of their own', async () => {
    const { user, box, unmount } = await openCard();
    const model = await control(box, /模型/);
    expect(model).toHaveTextContent('Opus 5.6');
    await user.click(model);
    const options = await optionNames();
    expect(options.slice(0, 5)).toEqual([
      '預設',
      'Opus 5.6',
      'Fable 5.2',
      'Sonnet 5.6',
      'Haiku 5.5',
    ]);
    expect(options.at(-1)).toBe('輸入模型編號…');
    const older = screen.getByRole('group', { name: '更多模型' });
    expect(within(older).getByRole('option', { name: 'Opus 5.5' })).toBeInTheDocument();
    unmount();
  });

  it('follow a newer Claude Code, with an effort nobody here knows', async () => {
    const { user, connection, box, unmount } = await openCard();
    await control(box, /模型.*|Opus 5\.6/);
    act(() => connection.scenarios.claudeCodeOffers(MOCK_NEWER_MODELS));
    await waitFor(async () => expect(await control(box, /模型/)).toHaveTextContent('Opus 6'));
    await user.click(await control(box, /強度/));
    await user.click(await screen.findByRole('option', { name: '極致' }));
    await waitFor(async () =>
      expect(await memberOf(connection, crewIds.design)).toMatchObject({
        model: 'opus',
        effort: 'ultra',
      }),
    );
    // Sonnet does not take it: the card goes back to the model's own.
    await user.click(await control(box, /模型/));
    await user.click(await screen.findByRole('option', { name: 'Sonnet 5.6' }));
    await waitFor(async () => {
      const member = await memberOf(connection, crewIds.design);
      expect(member).toMatchObject({ model: 'sonnet' });
      expect(member).not.toHaveProperty('effort');
    });
    unmount();
  });

  it('stay as they are in a list that is open', async () => {
    const { user, connection, box, unmount } = await openCard();
    const model = await control(box, /模型/);
    await user.click(model);
    await screen.findByRole('option', { name: 'Opus 5.6' });
    await act(async () => {
      connection.scenarios.claudeCodeOffers(MOCK_NEWER_MODELS);
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    expect(screen.getByRole('option', { name: 'Opus 5.6' })).toBeInTheDocument();
    expect(screen.queryByRole('option', { name: 'Opus 6' })).toBeNull();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('listbox')).toBeNull());
    expect(await control(box, /模型/)).toHaveTextContent('Opus 6');
    unmount();
  });

  it('take one the list does not have by its id, on a page of the same card', async () => {
    const { user, connection, box, unmount } = await openCard();
    await user.click(await control(box, /模型/));
    await user.click(await screen.findByRole('option', { name: '輸入模型編號…' }));
    const field = await within(box).findByRole('textbox', { name: '模型編號' });
    await user.type(field, 'claude-saga-7-1{Enter}');
    const model = await control(box, /模型/);
    expect(model).toHaveTextContent('Saga 7.1');
    await waitFor(async () =>
      expect((await memberOf(connection, crewIds.design))?.model).toBe('claude-saga-7-1'),
    );
    await user.click(model);
    expect(await screen.findByRole('option', { name: /^Saga 7\.1/ })).toHaveAttribute(
      'aria-selected',
      'true',
    );
    unmount();
  });
});
