import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { isBrowsingConversations } from '@/features/terminal/listFocus';
import { createMockConnection } from '@/ipc/mock';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { RenameOver, StartAccountDialog } from './SidebarDialogs';

const work = sampleInstance('work');
const SESSION = '0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f';
const TITLE = {
  title: '舊名字',
  isNamed: true,
  isCustom: true,
  automatic: '第一句話',
  place: 'app',
};
const page = document.createElement('div');

/** The list as the sidebar lays it out, one row in it, and a message box beside it. */
function layOut() {
  page.innerHTML = `
    <nav>
      <div class="scroller">
        <div role="treegrid">
          <div role="row" tabindex="-1" data-key="${SESSION}">
            <span data-row-title>${TITLE.title}</span>
          </div>
        </div>
      </div>
    </nav>
    <textarea></textarea>`;
  document.body.append(page);
  const part = (selector: string) => page.querySelector(selector) as HTMLElement;
  return {
    scroller: part('.scroller'),
    list: part('[role="treegrid"]'),
    row: part('[role="row"]'),
    message: part('textarea'),
  };
}

function Renaming({ list }: { list: HTMLElement }) {
  const [isRenaming, setIsRenaming] = useState(true);
  if (!isRenaming) return null;
  return (
    <RenameOver
      list={list}
      rowKey={SESSION}
      session={SESSION}
      title={TITLE}
      instance={work.instance.id}
      onEnd={() => setIsRenaming(false)}
    />
  );
}

const nameField = () => screen.findByRole('textbox', { name: '對話名稱' });

afterEach(() => {
  page.remove();
});

describe('the start dialog', () => {
  it('offers to start a stopped account and continue', async () => {
    const onStart = vi.fn();
    const { user } = renderWithProviders(
      <StartAccountDialog
        view={sampleInstance('work')}
        title="Fix the build"
        isOpen
        onStart={onStart}
        onCancel={() => {}}
      />,
    );
    const view = sampleInstance('work');
    expect(
      await screen.findByRole('alertdialog', {
        name: `要啟動「${view.instance.name}」嗎？`,
      }),
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '啟動並接續' }));
    expect(onStart).toHaveBeenCalledOnce();
  });

  it('says why a blocked company copy cannot start, with nothing to start', async () => {
    const base = sampleInstance('work');
    const view = { ...base, status: { ...base.status, copyRestricted: true, copyBlocked: true } };
    const onStart = vi.fn();
    const onCancel = vi.fn();
    const { user } = renderWithProviders(
      <StartAccountDialog
        view={view}
        title="Fix the build"
        isOpen
        onStart={onStart}
        onCancel={onCancel}
      />,
    );
    const dialog = await screen.findByRole('alertdialog', {
      name: `無法啟動「${view.instance.name}」`,
    });
    expect(dialog).toHaveTextContent('公司');
    expect(screen.queryByRole('button', { name: '啟動並接續' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '關閉' }));
    expect(onCancel).toHaveBeenCalled();
    expect(onStart).not.toHaveBeenCalled();
  });
});

describe('renaming a conversation in the list', () => {
  it('saves the name when the person clicks elsewhere, and leaves the keyboard there', async () => {
    const { list, message } = layOut();
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const { user } = renderWithProviders(<Renaming list={list} />, { connection });
    const field = await nameField();
    await user.clear(field);
    await user.type(field, 'new name');
    await user.click(message);
    await user.keyboard('hello');
    expect(message).toHaveValue('hello');
    expect(field).not.toBeInTheDocument();
    expect(call).toHaveBeenCalledWith('conversations.rename', {
      instance: work.instance.id,
      session: SESSION,
      title: 'new name',
    });
  });

  it.each(['{Enter}', '{Escape}'])('gives the row the keyboard again after %s', async (key) => {
    const { list, row } = layOut();
    const { user } = renderWithProviders(<Renaming list={list} />);
    await user.type(await nameField(), ' 2');
    await user.keyboard(key);
    await waitFor(() => expect(row).toHaveFocus());
  });

  it('gives it back too when the window went behind another meanwhile', async () => {
    const { list, row } = layOut();
    renderWithProviders(<Renaming list={list} />);
    // The window's own blur: the field is still the active element.
    fireEvent.blur(await nameField());
    await waitFor(() => expect(row).toHaveFocus());
  });

  it('keeps the keyboard from a conversation that comes up meanwhile', async () => {
    const { list } = layOut();
    renderWithProviders(<Renaming list={list} />);
    expect(await nameField()).toHaveFocus();
    expect(isBrowsingConversations()).toBe(true);
  });

  it('scrolls along with its row, and follows it to another place', async () => {
    const { list, row, scroller } = layOut();
    let top = 100;
    vi.spyOn(row, 'getBoundingClientRect').mockImplementation(
      () => ({ top, left: 0, right: 240, height: 30 }) as DOMRect,
    );
    scroller.scrollTop = 40;
    renderWithProviders(<Renaming list={list} />);
    const field = await nameField();
    // In what scrolls the list, but not in the list, whose keys would move the rows.
    expect(field.parentElement).toBe(scroller);
    expect(field.style.top).toBe('144px');

    top = 127;
    await act(async () => list.prepend(document.createElement('div')));
    expect(field.style.top).toBe('171px');
    // The row glides the last pixels of its entrance.
    top = 130;
    fireEvent.animationEnd(row);
    expect(field.style.top).toBe('174px');
  });
});
