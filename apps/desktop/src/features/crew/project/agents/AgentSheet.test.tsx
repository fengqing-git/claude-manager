import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { NewHostAgent } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { crewMock } from '../../lineup/testKit';
import { AgentSheet } from './AgentSheet';

const OPENCODE: NewHostAgent = {
  name: 'OpenCode',
  kind: 'cli',
  cli: 'opencode',
  program: '/opt/homebrew/bin/opencode',
  args: [],
  model: null,
  effort: null,
  concurrency: 1,
  codexHome: null,
};

/** The settings of an agent CLI from the catalog that is registered already. */
async function open(patch: Partial<NewHostAgent> = {}) {
  const { connection, call } = crewMock();
  const agent = await connection.client.call('team.addAgent', { ...OPENCODE, ...patch });
  const view = renderWithProviders(<AgentSheet agent={agent} isOpen onOpenChange={() => {}} />, {
    connection,
    path: '/team',
    route: '/team',
  });
  const sheet = within(await screen.findByRole('dialog', { name: `編輯「${agent.name}」` }));
  const save = () => view.user.click(sheet.getByRole('button', { name: '儲存' }));
  const saves = (what: Partial<NewHostAgent>) =>
    waitFor(() =>
      expect(call).toHaveBeenCalledWith('team.updateAgent', expect.objectContaining(what)),
    );
  return { ...view, call, sheet, save, saves };
}

describe('an agent CLI that lists its models', () => {
  it('has them to pick from, each with the efforts it takes', async () => {
    const { user, sheet, save, saves, unmount } = await open();
    const model = await sheet.findByRole('combobox', { name: /模型/ });
    expect(sheet.getByRole('button', { name: /推理強度/ })).toBeDisabled();
    expect(sheet.getByText('先選模型')).toBeVisible();
    await user.type(model, 'opus');
    await user.click(await screen.findByRole('option', { name: 'anthropic/claude-opus-5-6' }));
    expect(model).toHaveValue('anthropic/claude-opus-5-6');
    await user.click(sheet.getByRole('button', { name: /推理強度/ }));
    // Beside each level stands the word the CLI is given.
    await user.click(await screen.findByRole('option', { name: /^最高/ }));
    expect(sheet.getByText('傳給 agent 的值：max')).toBeVisible();
    await save();
    await saves({ model: 'anthropic/claude-opus-5-6', effort: 'max' });
    unmount();
  });

  it('takes a name the list does not have, and refuses what is no name', async () => {
    const { user, call, sheet, save, saves, unmount } = await open();
    const model = await sheet.findByRole('combobox', { name: /模型/ });
    await user.type(model, '--yolo');
    await save();
    expect(await sheet.findByText(/^模型名稱只能有英文字母/)).toBeVisible();
    expect(call).not.toHaveBeenCalledWith('team.updateAgent', expect.anything());
    await user.clear(model);
    await user.type(model, 'local/my-model');
    await user.tab();
    expect(model).toHaveValue('local/my-model');
    await save();
    await saves({ model: 'local/my-model', effort: null });
    unmount();
  });
});

describe('an agent CLI that cannot list its models', () => {
  it('has them typed, with every effort the CLI takes', async () => {
    const { user, sheet, save, saves, unmount } = await open({
      name: 'Vibe',
      cli: 'vibe',
      program: '/opt/homebrew/bin/vibe',
    });
    await user.type(await sheet.findByRole('textbox', { name: '模型' }), 'mistral-large-4-0');
    await user.click(sheet.getByRole('button', { name: /推理強度/ }));
    await user.click(await screen.findByRole('option', { name: /^關閉/ }));
    expect(sheet.getByText('不是每個模型都支援每一級')).toBeVisible();
    await save();
    await saves({ model: 'mistral-large-4-0', effort: 'off' });
    unmount();
  });

  it('loses an effort that only goes with a model when that is cleared', async () => {
    const { user, sheet, save, saves, unmount } = await open({
      name: 'DSH',
      cli: 'deepseek-harness',
      program: '/opt/homebrew/bin/dsh',
      model: 'deepseek-v4-pro',
      effort: 'max',
    });
    const effort = await sheet.findByRole('button', { name: /推理強度/ });
    expect(effort).toBeEnabled();
    expect(effort).toHaveTextContent('最高');
    await user.clear(sheet.getByRole('textbox', { name: '模型' }));
    expect(effort).toBeDisabled();
    expect(sheet.getByText('先選模型')).toBeVisible();
    await save();
    await saves({ model: null, effort: null });
    unmount();
  });
});

describe('an agent CLI that takes neither', () => {
  it('shows no field for them', async () => {
    const { sheet, unmount } = await open({
      name: 'Cursor',
      cli: 'cursor',
      program: '/opt/homebrew/bin/cursor-agent',
    });
    expect(await sheet.findByRole('textbox', { name: '名稱' })).toHaveValue('Cursor');
    expect(sheet.queryByText('模型')).toBeNull();
    expect(sheet.queryByText('推理強度')).toBeNull();
    unmount();
  });
});
