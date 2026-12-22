import { waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { crewIds } from '@/ipc/mock/crew/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { resetSeen } from './attention/seenStore';
import { CrewPage } from './CrewPage';
import { crewMock, findLead, findRail, findTask, rowOf, unfoldRail } from './crewTestKit';

let dispose: (() => void) | null = null;

beforeEach(() => {
  localStorage.removeItem('cm:crew-place');
  resetSeen(Date.now() - 60 * 60_000);
});
afterEach(() => {
  dispose?.();
  dispose = null;
});

/** The page with the sample project, its tasks changed first. */
function open(path: string, change: (crew: ReturnType<typeof crewMock>['crew']) => void) {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  change(crew);
  return renderWithProviders(<CrewPage />, { path, route: '/team', connection });
}

/**
 * 前端's card works with its account's desktop sign-in, whose Claude Code still means Opus 5.5 by
 * `opus`; the account itself works with the CLI's, where it is Opus 5.6.
 */
async function openWithDesktop(path: string) {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  connection.scenarios.engines(2, 'both');
  const { client } = connection;
  const { call } = client;
  const models = [{ id: 'opus', label: 'Opus 5.5', model: 'claude-opus-5-5' }];
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    const answer: unknown = await call.call(client, method, params);
    const isDesktops =
      method === 'claude.models' && (params as { engine?: string }).engine === 'desktop';
    return (isDesktops ? { ...(answer as object), models } : answer) as never;
  });
  const project = (await client.call('crew.projects', null)).find(({ id }) => id === crewIds.app);
  const card = project?.members.find(({ id }) => id === crewIds.frontend);
  if (!card) throw new Error('no 前端');
  const { name, seats, worker } = card;
  await client.call('crew.updateMember', {
    project: crewIds.app,
    id: card.id,
    member: { name, seats, worker, engine: 'desktop' },
  });
  crew.changeTask('t00002', { model: 'opus', effort: 'high' });
  return renderWithProviders(<CrewPage />, { path, route: '/team', connection });
}

/** The model and effort part of a row or a header. */
const tagIn = (box: HTMLElement) => box.querySelector<HTMLElement>('[title^="模型："]');
const tagOf = (box: HTMLElement) => tagIn(box)?.textContent ?? null;

describe('what each task works with', () => {
  it('shows in every row: what its program said, its agent’s settings, else the default', async () => {
    open('/team', (crew) => {
      crew.changeTask('t00002', { model: 'claude-opus-6-1', effort: 'xhigh' });
      crew.changeTask('t00004', { model: undefined, effort: undefined, tier: undefined });
    });
    const rail = await findRail();
    await waitFor(() => expect(rowOf(rail, 't00002')).not.toBeNull());
    const said = rowOf(rail, 't00002') as HTMLElement;
    expect(tagOf(said)).toBe('Opus 6.1 · 極高強度');
    expect(said).toHaveAccessibleName(/模型：Opus 6.1，推理強度：極高/);
    // Codex, with nothing said and nothing chosen: the agent's own settings.
    await waitFor(() =>
      expect(tagOf(rowOf(rail, 't00004') as HTMLElement)).toBe('gpt-5.5-codex · 高強度'),
    );
    // An agent nobody set and that has not started: its own default.
    await unfoldRail(rail, '等待中');
    const quiet = rowOf(rail, 't00007') as HTMLElement;
    expect(tagOf(quiet)).toBe('預設模型 · 預設強度');
    expect(quiet).toHaveAccessibleName(/模型：預設，推理強度：預設/);
  });

  it('shows a Claude and a Codex example in the sample project', async () => {
    open('/team', () => {});
    const rail = await findRail();
    await waitFor(() => expect(rowOf(rail, 't00002')).not.toBeNull());
    expect(tagOf(rowOf(rail, 't00002') as HTMLElement)).toBe('Opus 5.6 · 高強度');
    const codex = rowOf(rail, 't00003') as HTMLElement;
    expect(tagOf(codex)).toBe('gpt-5.5-codex · 高強度');
    expect(codex).toHaveAccessibleName(/速度：Fast/);
    expect(tagIn(codex)?.querySelectorAll('svg')).toHaveLength(1);
  });

  it('names them in 駕駛員’s task cards too, without changing what opens a task', async () => {
    open('/team', () => {});
    const lead = await findLead();
    const [claude] = await within(lead).findAllByRole('button', { name: '打開「登入頁表單樣式」' });
    expect(claude).toHaveTextContent('Opus 5.6 · 高強度');
    expect(claude).toHaveAccessibleDescription('模型：Opus 5.6，推理強度：高');
    const [codex] = within(lead).getAllByRole('button', { name: '打開「登入狀態與權杖更新」' });
    expect(codex).toHaveTextContent('gpt-5.5-codex · 高強度');
    expect(codex).toHaveAccessibleDescription('模型：gpt-5.5-codex，推理強度：高，速度：Fast');
  });

  it('marks a faster speed in the row with its bolts and its name', async () => {
    open('/team', (crew) => {
      crew.changeTask('t00003', { model: 'gpt-5.5', effort: 'none', tier: 'ultrafast' });
      crew.changeTask('t00004', { tier: 'default' });
    });
    const rail = await findRail();
    await waitFor(() => expect(rowOf(rail, 't00003')).not.toBeNull());
    const fast = rowOf(rail, 't00003') as HTMLElement;
    expect(tagOf(fast)).toBe('gpt-5.5 · 不推理');
    expect(fast).toHaveAccessibleName(/推理強度：不推理，速度：Ultrafast/);
    expect(tagIn(fast)?.querySelectorAll('svg')).toHaveLength(2);
    const standard = rowOf(rail, 't00004') as HTMLElement;
    expect(tagIn(standard)?.querySelector('svg')).toBeNull();
    expect(standard).not.toHaveAccessibleName(/速度/);
  });

  it('heads a task’s conversation under who does it', async () => {
    open('/team?task=t00002', (crew) => {
      crew.changeTask('t00002', { model: 'sonnet', effort: 'max' });
    });
    const view = await findTask('登入頁表單樣式');
    const label = await within(view).findByText('模型：Sonnet 5.6，推理強度：最高');
    const setup = label.parentElement;
    expect(tagOf(setup as HTMLElement)).toBe('Sonnet 5.6 · 最高強度');
    // Right under who does it and how it goes.
    expect(setup?.previousElementSibling).toHaveTextContent(/^前端 · /);
  });

  it('names an alias as the engine of the card has it, wherever the task shows', async () => {
    await openWithDesktop('/team');
    const rail = await findRail();
    await waitFor(() =>
      expect(tagOf(rowOf(rail, 't00002') as HTMLElement)).toBe('Opus 5.5 · 高強度'),
    );
    const lead = await findLead();
    const [chip] = await within(lead).findAllByRole('button', { name: '打開「登入頁表單樣式」' });
    expect(chip).toHaveTextContent('Opus 5.5 · 高強度');
  });

  it('heads the conversation of such a task with that name too', async () => {
    await openWithDesktop('/team?task=t00002');
    const view = await findTask('登入頁表單樣式');
    expect(await within(view).findByText('模型：Opus 5.5，推理強度：高')).toBeInTheDocument();
  });

  it('heads a Codex task with its model, its effort and its speed', async () => {
    open('/team?task=t00003', (crew) => {
      crew.changeTask('t00003', { model: 'gpt-5.5-codex', effort: 'high' });
    });
    const view = await findTask('登入狀態與權杖更新');
    expect(await within(view).findByText('Fast')).toBeInTheDocument();
    expect(tagOf(view)).toBe('gpt-5.5-codex · 高強度');
  });
});
