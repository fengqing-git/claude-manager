import { screen, waitFor, within } from '@testing-library/react';
import type { ReactNode } from 'react';
import { expect, it, vi } from 'vitest';
import type { LinkedWindowInfo } from '@/ipc/client';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import type { Language } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { Sheet } from '@/ui/Sheet';
import { LinkedStrip } from './LinkedStrip';

const ADA = mockLinkedWindow('Ada');

function show(linked: LinkedWindowInfo = ADA, page?: ReactNode, language?: Language) {
  return renderWithProviders(
    <>
      <LinkedStrip linked={linked} />
      {page}
    </>,
    { language },
  );
}

it('says whose computer the window shows and which plugin opened it', async () => {
  const view = show();
  const strip = await screen.findByRole('region', { name: '這是「Ada」的電腦 由「Weather」連接' });
  expect(within(strip).getByText('Ada')).toBeVisible();
  view.unmount();
});

it.each<[Language, string, string, string]>([
  ['zh-TW', '這是「', '」的電腦', '由「Weather」連接'],
  ['zh-CN', '这是“', '”的电脑', '由“Weather”连接'],
  ['ja', '「', '」のコンピュータです', '「Weather」による接続'],
  ['en', 'This is the computer of “', '”', 'Connected by “Weather”'],
])(
  'keeps its words around a long name, all of it on hover: %s',
  async (language, before, after, by) => {
    const label = '很長的名字'.repeat(16);
    const view = show({ ...ADA, bannerLabel: label }, undefined, language);
    // An element of its own, which alone is cut.
    const name = await screen.findByText(label);
    expect(name.previousSibling).toHaveTextContent(before);
    expect(name.nextSibling).toHaveTextContent(after);
    const text = screen.getByTitle(`${before}${label}${after} · ${by}`);
    expect(text).toContainElement(name);
    expect(text).toHaveTextContent(by);
    expect(text).toHaveAttribute('data-tauri-drag-region');
    view.unmount();
  },
);

it('shows the name as plain text, however it reads', async () => {
  const label = '<b>Ada</b> {{plugin}} $t(common.close)';
  const view = show({ ...ADA, bannerLabel: label });
  const name = await screen.findByText(label);
  expect(name.tagName).toBe('BDI');
  expect(name.childElementCount).toBe(0);
  view.unmount();
});

it('asks before it ends the window, with the cursor on Cancel', async () => {
  const view = show();
  const end = vi.spyOn(view.connection.host, 'endLinkedWindow').mockResolvedValue();
  await view.user.click(await screen.findByRole('button', { name: '中斷連線' }));

  const dialog = await screen.findByRole('alertdialog', { name: '中斷和「Ada」的電腦的連線？' });
  const cancel = within(dialog).getByRole('button', { name: '取消' });
  await waitFor(() => expect(cancel).toHaveFocus());
  await view.user.click(cancel);
  await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
  expect(end).not.toHaveBeenCalled();

  await view.user.click(screen.getByRole('button', { name: '中斷連線' }));
  const again = await screen.findByRole('alertdialog');
  await view.user.click(within(again).getByRole('button', { name: '中斷連線' }));
  expect(end).toHaveBeenCalledTimes(1);
  view.unmount();
});

it('stays within reach while a page has a dialog open', async () => {
  const view = show(
    ADA,
    <Sheet isOpen title="A page’s sheet">
      <p>Words</p>
    </Sheet>,
  );
  await screen.findByRole('dialog', { name: 'A page’s sheet' });
  // Found by its role: a modal hides everything else from screen readers.
  await view.user.click(screen.getByRole('button', { name: '中斷連線' }));
  expect(await screen.findByRole('alertdialog')).toBeVisible();
  view.unmount();
});
