import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { latestMockCrew } from '@/ipc/mock/crew';
import { crewIds } from '@/ipc/mock/crew/samples';
import type { NewHostAgent } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LineupTab } from '../LineupTab';
import { crewMock, findCard, memberOf, resetCrew, useSampleProject } from '../testKit';

function Tab() {
  const project = useSampleProject();
  return project ? <LineupTab project={project} /> : null;
}

/** The settings of a card that an agent CLI from the catalog does. */
async function openCard(cli: string, patch: Partial<NewHostAgent> = {}) {
  const { connection } = crewMock();
  const agent = await connection.client.call('team.addAgent', {
    name: cli,
    kind: 'cli',
    cli,
    program: `/opt/homebrew/bin/${cli}`,
    args: [],
    model: null,
    effort: null,
    concurrency: 1,
    codexHome: null,
    ...patch,
  });
  latestMockCrew()?.workers.push({
    worker: { agent: agent.id },
    name: agent.name,
    kind: agent.kind,
    state: 'ready',
    windows: [],
    running: [],
    isLive: true,
  });
  const card = await memberOf(connection, crewIds.research);
  if (!card) throw new Error('the sample card is gone');
  await connection.client.call('crew.updateMember', {
    project: crewIds.app,
    id: card.id,
    member: { name: card.name, worker: { agent: agent.id }, seats: card.seats },
  });
  const view = renderWithProviders(<Tab />, { connection, path: '/team', route: '/team' });
  await view.user.click(await findCard('調研'));
  const box = within(await screen.findByRole('dialog', { name: '「調研」的設定' }));
  const has = (what: object) =>
    waitFor(async () => expect(await memberOf(connection, crewIds.research)).toMatchObject(what));
  return { ...view, connection, box, has };
}

afterEach(resetCrew);

describe('the model of a card an agent CLI does', () => {
  it('is found among those it lists, and brings its efforts', async () => {
    const { user, box, has, unmount } = await openCard('opencode');
    const row = await box.findByRole('button', { name: /模型.*預設/ });
    expect(box.getByText('先選模型')).toBeVisible();
    await user.click(row);
    const field = await box.findByRole('searchbox', { name: '搜尋或輸入模型名稱' });
    expect(field).toHaveFocus();
    await waitFor(() => expect(box.getAllByRole('option')).toHaveLength(11));
    await user.type(field, 'opus{Enter}');
    await has({ model: 'anthropic/claude-opus-5-6' });
    expect(
      await box.findByRole('button', { name: /模型.*anthropic\/claude-opus-5-6/ }),
    ).toBeVisible();
    await user.click(box.getByRole('button', { name: /強度/ }));
    await user.click(await screen.findByRole('option', { name: '最高' }));
    await has({ model: 'anthropic/claude-opus-5-6', effort: 'max' });
    unmount();
  });

  it('may be a name typed in full, and loses an effort only one in the list lacks', async () => {
    const { user, connection, box, has, unmount } = await openCard('opencode', {
      model: 'anthropic/claude-opus-5-6',
    });
    await user.click(await box.findByRole('button', { name: /強度/ }));
    await user.click(await screen.findByRole('option', { name: '最高' }));
    await has({ effort: 'max' });
    await user.click(box.getByRole('button', { name: /模型/ }));
    expect(await box.findByText('用這個 agent 設定的 anthropic/claude-opus-5-6')).toBeVisible();
    const field = await box.findByRole('searchbox');
    await user.type(field, '--yolo');
    // Said under the field, and once more for a screen reader.
    const why = /^模型名稱只能有英文字母/;
    expect(await box.findByText(why, { ignore: '[role=status]' })).toBeVisible();
    expect(box.getByText(why, { selector: '[role=status]' })).toBeInTheDocument();
    await user.clear(field);
    await user.type(field, 'local/my-model');
    await user.click(await box.findByRole('option', { name: '使用「local/my-model」' }));
    await has({ model: 'local/my-model', effort: 'max' });
    await user.click(await box.findByRole('button', { name: /模型.*local\/my-model/ }));
    await user.click(await box.findByRole('option', { name: 'opencode/grok-code' }));
    await waitFor(async () => {
      const member = await memberOf(connection, crewIds.research);
      expect(member).toMatchObject({ model: 'opencode/grok-code' });
      expect(member).not.toHaveProperty('effort');
    });
    await waitFor(() => expect(box.queryByRole('button', { name: /強度/ })).toBeNull());
    unmount();
  });

  it('is typed for one that lists none, and goes back to the default', async () => {
    const { user, box, has, unmount } = await openCard('vibe');
    await user.click(await box.findByRole('button', { name: /模型/ }));
    const field = await box.findByRole('searchbox', { name: '輸入模型名稱' });
    expect(box.getByText('Mistral Vibe 不會列出它的模型，請輸入它認得的名稱。')).toBeVisible();
    await user.type(field, 'mistral-large-4-0{Enter}');
    await has({ model: 'mistral-large-4-0' });
    await user.click(await box.findByRole('button', { name: /模型.*mistral-large-4-0/ }));
    await user.click(await box.findByRole('option', { name: /^預設/ }));
    await user.click(await box.findByRole('button', { name: /模型.*預設/ }));
    unmount();
  });

  it('goes back to its row, also when the one in use is picked again', async () => {
    const { user, connection, box, has, unmount } = await openCard('opencode');
    const call = vi.mocked(connection.client.call);
    await user.click(await box.findByRole('button', { name: /模型.*預設/ }));
    await user.click(await box.findByRole('option', { name: 'anthropic/claude-opus-5-6' }));
    await has({ model: 'anthropic/claude-opus-5-6' });
    const row = () => box.getByRole('button', { name: /模型.*anthropic\/claude-opus-5-6/ });
    await waitFor(() => expect(row()).toHaveFocus());
    call.mockClear();
    await user.keyboard('{Enter}');
    await user.click(await box.findByRole('option', { name: /claude-opus-5-6/, selected: true }));
    await waitFor(() => expect(row()).toHaveFocus());
    await user.keyboard('{Enter}');
    await user.type(await box.findByRole('searchbox'), 'opus{Enter}');
    await waitFor(() => expect(row()).toHaveFocus());
    expect(call.mock.calls.some(([method]) => method === 'crew.updateMember')).toBe(false);
    unmount();
  });

  it('is not there for one that takes none', async () => {
    const { box, unmount } = await openCard('cursor');
    expect(await box.findByRole('textbox', { name: '名稱' })).toBeVisible();
    expect(box.queryByRole('button', { name: /模型/ })).toBeNull();
    expect(box.queryByRole('button', { name: /強度/ })).toBeNull();
    unmount();
  });
});
