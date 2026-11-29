import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { teamIds } from '@/ipc/mock/teams/samples';
import { kibibytes, lineRange, refusedLine, secretLines } from '../settings/memory/memoryModel';
import { openTeamFile } from './teamFileTestKit';

const team = { id: teamIds.app };
const memory = () => screen.getByRole('region', { name: '團隊記憶' });

/** The memory open for words, as 編輯 opens it. */
async function setup() {
  const view = await openTeamFile({ section: 'memory' });
  await view.user.click(await within(memory()).findByRole('button', { name: '編輯' }));
  return view;
}

describe('the team memory', () => {
  it('reads as a page: headings, points and code, with who updated it last', async () => {
    const view = await openTeamFile({ section: 'memory' });
    const part = memory();
    expect(await within(part).findByText('慣例')).toBeVisible();
    expect(within(part).getByText('cargo clippy -D warnings').tagName).toBe('CODE');
    expect(within(part).getByText(/^監工更新於 /)).toBeVisible();
    expect(
      within(part).getByText('監工和成員接任務時都會讀到；完成任務學到的事，監工會補進來。'),
    ).toBeVisible();
    expect(within(part).queryByRole('textbox')).toBeNull();
    view.unmount();
  });

  it('warns of a line that looks like a secret, and names the line the daemon refused', async () => {
    const view = await setup();
    const editor = await screen.findByRole('textbox', { name: '團隊記憶' });
    await view.user.click(editor);
    await view.user.keyboard('{Control>}{End}{/Control}{Enter}password = hunter2');
    expect(await screen.findByText(/行看起來像密碼或金鑰，存檔時會被拒絕/)).toBeVisible();
    await view.user.click(within(memory()).getByRole('button', { name: '儲存' }));
    const refused = await screen.findByRole('alert');
    expect(refused).toHaveTextContent(/^第 \d+ 行看起來像密碼或金鑰，沒有存下/);
    // The refused line is selected, ready to remove.
    const area = editor as HTMLTextAreaElement;
    expect(area.value.slice(area.selectionStart, area.selectionEnd)).toBe('password = hunter2');
    view.unmount();
  });

  it('says when 監工 wrote meanwhile and keeps the person’s words until they choose', async () => {
    const view = await setup();
    const editor = await screen.findByRole('textbox', { name: '團隊記憶' });
    await view.user.click(editor);
    await view.user.keyboard('{Control>}{End}{/Control}{Enter}- 我的新規則');
    const latest = await view.connection.client.call('teams.memory', { team: team.id });
    await act(() =>
      view.connection.client.call('teams.setMemory', {
        team: team.id,
        text: `${latest.text}\n- 監工的規則`,
        revision: latest.revision,
      }),
    );
    expect(await screen.findByText('你剛改過團隊記憶')).toBeVisible();
    expect((editor as HTMLTextAreaElement).value).toContain('我的新規則');
    await view.user.click(screen.getByRole('button', { name: '用我的版本覆蓋' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setMemory', {
        team: team.id,
        text: expect.stringContaining('我的新規則'),
        revision: latest.revision + 1,
      }),
    );
    await waitFor(() => expect(screen.queryByText('你剛改過團隊記憶')).toBeNull());
    view.unmount();
  });

  it('keeps what the person typed while a save was on its way, with no false conflict', async () => {
    const view = await setup();
    const editor = await screen.findByRole('textbox', { name: '團隊記憶' });
    let land: () => void = () => undefined;
    view.call.mockImplementation((async (method: string, params: never) => {
      if (method === 'teams.setMemory') await new Promise<void>((resolve) => (land = resolve));
      return view.original(method as never, params);
    }) as never);
    await view.user.click(editor);
    await view.user.keyboard('{Control>}{End}{/Control}{Enter}- 先存這行');
    await view.user.click(within(memory()).getByRole('button', { name: '儲存' }));
    await view.user.click(editor);
    await view.user.keyboard('{Control>}{End}{/Control}{Enter}- 存檔時打的這行');
    await act(async () => land());
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setMemory', expect.anything()),
    );
    expect((editor as HTMLTextAreaElement).value).toContain('- 先存這行\n- 存檔時打的這行');
    expect(screen.queryByText('你剛改過團隊記憶')).toBeNull();
    // Still open on what was typed meanwhile.
    expect(screen.getByRole('textbox', { name: '團隊記憶' })).toBeVisible();
    view.unmount();
  });

  it('puts back what is kept when the person cancels, and keeps an edit when saved', async () => {
    const view = await setup();
    const editor = await screen.findByRole('textbox', { name: '團隊記憶' });
    await view.user.type(editor, ' extra');
    await view.user.click(within(memory()).getByRole('button', { name: '取消' }));
    expect(within(memory()).queryByRole('textbox')).toBeNull();
    expect(memory()).not.toHaveTextContent('extra');
    await view.user.click(within(memory()).getByRole('button', { name: '編輯' }));
    await view.user.type(
      await screen.findByRole('textbox', { name: '團隊記憶' }),
      '{Control>}{End}{/Control}{Enter}- 新的一行',
    );
    await view.user.click(within(memory()).getByRole('button', { name: '儲存' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setMemory', {
        team: team.id,
        text: expect.stringContaining('- 新的一行'),
        revision: 4,
      }),
    );
    expect(await within(memory()).findByText('新的一行')).toBeVisible();
    view.unmount();
  });
});

describe('the memory checks', () => {
  it('flag keys, tokens and passwords by line, and nothing else', () => {
    const text = [
      '## 慣例',
      'token 前綴是 sk-',
      'export KEY=sk-abcdefghijklmnopqrstuvwx',
      '-----BEGIN OPENSSH PRIVATE KEY-----',
      'password: swordfish',
      'AKIAABCDEFGHIJKLMNOP',
    ].join('\n');
    expect(secretLines(text)).toEqual([3, 4, 5, 6]);
  });

  it('read the refused line from the daemon’s answer, and select it', () => {
    expect(
      refusedLine({
        code: 'invalid_request',
        message: 'secret',
        params: { reason: 'secret', line: '3' },
      }),
    ).toBe(3);
    expect(refusedLine({ code: 'conflict', message: 'x' })).toBeNull();
    expect(lineRange('ab\ncde\nf', 2)).toEqual([3, 6]);
  });

  it('give the size in the person’s own units and decimals', () => {
    expect(kibibytes(512, 'en')).toBe('512 byte');
    expect(kibibytes(1536, 'en')).toBe('1.5 kB');
    expect(kibibytes(1536, 'de')).toBe('1,5 kB');
  });
});
