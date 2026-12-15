import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { crewIds, goalIds, latestMockCrew } from '@/ipc/mock/crew';
import { renderWithProviders } from '@/test/renderWithProviders';
import { crewMock, resetCrew, useSampleProject } from '../lineup/testKit';
import { DecisionsEntry } from './DecisionsEntry';
import { DecisionsSheet } from './DecisionsSheet';

const SIGN_IN = '錯誤訊息要不要寫出是帳號還是密碼錯？';
const SCROLL = '捲動時要不要先停掉預覽圖的動畫？';

function Live() {
  const project = useSampleProject();
  return project ? <DecisionsEntry project={project} /> : null;
}

/** The rows of the sheet's list, not the options inside them. */
function rowsOf(sheet: HTMLElement): HTMLElement[] {
  const list = within(sheet).getByRole('list', { name: '決定紀錄' });
  return [...list.children] as HTMLElement[];
}

afterEach(() => resetCrew());

describe('決定紀錄', () => {
  it('lists what the person decided, the newest first, and finds it by its words', async () => {
    const { connection, call } = crewMock();
    const view = renderWithProviders(<Live />, { connection, path: '/team', route: '/team' });
    await view.user.click(await screen.findByRole('button', { name: '決定紀錄' }));
    const sheet = await screen.findByRole('dialog', { name: '決定紀錄' });
    await within(sheet).findByText(SIGN_IN);
    const rows = rowsOf(sheet);
    expect(rows).toHaveLength(4);
    expect(rows[0]).toHaveTextContent(SIGN_IN);
    expect(rows[0]).toHaveTextContent('緊急');
    expect(rows[0]).toHaveTextContent('只說登入失敗已選');
    expect(rows[0]).toHaveTextContent('你回答了');
    expect(rows[1]).toHaveTextContent('停掉，捲完再播');
    expect(rows[2]).toHaveTextContent('給你的話');
    expect(rows[2]).toHaveTextContent('你看過了');
    expect(rows[3]).toHaveTextContent('不急');
    expect(rows[3]).toHaveTextContent('你表示不用回答');

    await view.user.type(within(sheet).getByRole('searchbox', { name: '搜尋問題或回答' }), '動畫');
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith(
        'crew.decisions',
        expect.objectContaining({ project: crewIds.app, text: '動畫' }),
      ),
    );
    await waitFor(() => expect(within(sheet).queryByText(SIGN_IN)).toBeNull());
    expect(rowsOf(sheet)).toHaveLength(1);
    expect(within(sheet).getByText(SCROLL)).toBeInTheDocument();

    await view.user.clear(within(sheet).getByRole('searchbox', { name: '搜尋問題或回答' }));
    await view.user.type(within(sheet).getByRole('searchbox', { name: '搜尋問題或回答' }), '沒有');
    expect(await within(sheet).findByText('沒有含「沒有」的紀錄')).toBeInTheDocument();
    view.unmount();
  });

  it('names the plugin that settled one, never the person', async () => {
    const { connection } = crewMock();
    const at = new Date().toISOString();
    latestMockCrew()?.decisions.unshift({
      id: 'kd0004',
      goal: goalIds.scroll,
      title: '',
      kind: 'report',
      text: '預覽圖改成捲完才載入。',
      by: 'plugin',
      plugin: { id: 'p1', slug: 'tidy', name: 'Tidy' },
      askedAt: at,
      at,
    });
    const view = renderWithProviders(
      <DecisionsSheet project={crewIds.app} goal={goalIds.scroll} isOpen onOpenChange={() => {}} />,
      { connection, path: '/team', route: '/team' },
    );
    const sheet = await screen.findByRole('dialog', { name: '決定紀錄' });
    const row = (await within(sheet).findByText('預覽圖改成捲完才載入。')).closest('li');
    expect(row).toHaveTextContent('插件「Tidy」看過了');
    expect(row).not.toHaveTextContent('你看過了');
    expect(rowsOf(sheet)[1]).toHaveTextContent('你回答了');
    view.unmount();
  });

  it('opens on a goal’s own decisions and widens to the whole project', async () => {
    const { connection } = crewMock();
    const view = renderWithProviders(
      <DecisionsSheet project={crewIds.app} goal={goalIds.scroll} isOpen onOpenChange={() => {}} />,
      { connection, path: '/team', route: '/team' },
    );
    const sheet = await screen.findByRole('dialog', { name: '決定紀錄' });
    await within(sheet).findByText(SCROLL);
    expect(rowsOf(sheet)).toHaveLength(1);
    expect(within(sheet).getByRole('radio', { name: '這個目標' })).toBeChecked();

    await view.user.click(within(sheet).getByRole('radio', { name: '整個專案' }));
    await within(sheet).findByText(SIGN_IN);
    expect(rowsOf(sheet)).toHaveLength(4);
    expect(within(sheet).getAllByRole('button', { name: '登入頁改版並補測試' })).toHaveLength(2);
    view.unmount();
  });
});
