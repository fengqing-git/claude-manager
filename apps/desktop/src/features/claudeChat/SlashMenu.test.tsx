import { act, fireEvent, screen } from '@testing-library/react';
import { useState } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { patchChat, showChat } from './chatTestKit';
import { SlashMenu, useSlashMenu } from './SlashMenu';

const TAB = 'tab';
const put = vi.fn();
const run = vi.fn();
const taken = vi.fn();

const named = (names: readonly string[]) =>
  names.map((name) => ({ name, description: `about ${name}` }));

/** A box holding `initial`, the caret at its end by default; `taken` hears if a key was taken. */
function Box({
  initial,
  caret,
  hasAttachments = false,
}: {
  initial: string;
  caret?: number;
  hasAttachments?: boolean;
}) {
  const [text, setText] = useState(initial);
  const slash = useSlashMenu(TAB, text, caret ?? text.length, hasAttachments);
  return (
    <>
      <textarea
        aria-label="box"
        value={text}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => taken(slash.onKeyDown(event, { put, run }))}
        {...slash.fieldProps}
      />
      <SlashMenu slash={slash} onPick={put} />
    </>
  );
}

const THIRTY = Array.from({ length: 30 }, (_, index) => `c${index}`);

const press = (key: string, held = {}) =>
  fireEvent.keyDown(screen.getByRole('textbox'), { key, ...held });
const rows = () => screen.getAllByRole('option');
const nameOf = (row: HTMLElement | undefined) => row?.firstElementChild?.textContent;
const highlightedRow = () => rows().find((row) => row.hasAttribute('data-active'));
const highlighted = () => nameOf(highlightedRow());
/** What the highlighted row says of the two keys. */
const keys = () => highlightedRow()?.lastElementChild?.textContent;
const listed = () => rows()[0]?.parentElement as HTMLElement;
/** Where the row stands that `words` are beside. */
const rowTopOf = (words: string) =>
  screen.getByText(words).closest<HTMLElement>('[style]')?.style.getPropertyValue('--row-top');

async function mount(text: string, ...names: string[]) {
  act(() => patchChat(TAB, { commands: named(names) }));
  renderWithProviders(<Box initial={text} />);
  await screen.findByRole('textbox');
}

beforeEach(() => {
  vi.clearAllMocks();
  showChat(TAB);
});

describe('SlashMenu', () => {
  it('runs the highlighted command on Enter and completes it on Tab', async () => {
    await mount('/co', 'compact', 'context');
    expect(keys()).toBe('↵執行Tab補全');
    press('ArrowDown');
    press('Enter');
    expect(run).toHaveBeenCalledWith('/context');
    expect(put).not.toHaveBeenCalled();
    press('Tab');
    expect(put).toHaveBeenCalledWith({ text: '/context ', caret: 9 });
    expect(run).toHaveBeenCalledTimes(1);
    expect(taken).toHaveBeenLastCalledWith(true);
  });

  it.each([
    ['/bt', 'btw'],
    ['/c', 'cd'],
  ])('completes %s on Enter too, as /%s is nothing without words after it', async (typed, name) => {
    await mount(typed, name, 'compact');
    expect(keys()).toBe('↵Tab補全');
    press('Enter');
    expect(put).toHaveBeenLastCalledWith({ text: `/${name} `, caret: name.length + 2 });
    // Typed whole, it waits for them all the same.
    fireEvent.change(screen.getByRole('textbox'), { target: { value: `/${name}` } });
    press('Enter');
    expect(put).toHaveBeenCalledTimes(2);
    expect(run).not.toHaveBeenCalled();
  });

  it('runs on one Enter a command that opens a screen when nothing follows it', async () => {
    await mount('/goal', 'goal', 'compact');
    expect(keys()).toBe('↵執行Tab補全');
    press('Enter');
    expect(run).toHaveBeenCalledExactlyOnceWith('/goal');
    expect(put).not.toHaveBeenCalled();
  });

  it('gives words typed before the `/` to no command on Enter until one is named or chosen', async () => {
    act(() => patchChat(TAB, { commands: named(['add-dir', 'compact', 'review']) }));
    renderWithProviders(<Box initial="/ fix the login" caret={1} />);
    await screen.findByRole('textbox');
    expect(keys()).toBe('↵Tab補全');
    press('Enter');
    press('Enter', { metaKey: true });
    expect(put.mock.calls).toEqual([
      [{ text: '/add-dir fix the login', caret: 9 }],
      [{ text: '/add-dir fix the login', caret: 9 }],
    ]);
    // A pointer that happens to be there chooses nothing.
    const other = rows()[1] as HTMLElement;
    fireEvent.mouseMove(other, { screenX: 9, movementX: 8 });
    expect(highlighted()).toBe('/compact');
    expect(keys()).toBe('↵Tab補全');
    press('Enter');
    expect(put).toHaveBeenLastCalledWith({ text: '/compact fix the login', caret: 9 });
    expect(run).not.toHaveBeenCalled();
    fireEvent.change(screen.getByRole('textbox'), { target: { value: '/r fix the login' } });
    press('Enter');
    expect(run).toHaveBeenCalledExactlyOnceWith('/review fix the login');
  });

  it.each([{}, { metaKey: true }, { ctrlKey: true }])(
    'runs one the arrows chose with the words that were there, on one Enter %j',
    async (held) => {
      act(() => patchChat(TAB, { commands: named(['add-dir', 'compact', 'review']) }));
      renderWithProviders(<Box initial="/ fix the login" caret={1} />);
      await screen.findByRole('textbox');
      press('ArrowUp');
      expect(highlighted()).toBe('/review');
      expect(keys()).toBe('↵執行Tab補全');
      press('Enter', held);
      expect(run).toHaveBeenCalledExactlyOnceWith('/review fix the login');
      expect(put).not.toHaveBeenCalled();
    },
  );

  it('gives what is attached to no command on Enter until one is named or chosen', async () => {
    act(() => patchChat(TAB, { commands: named(['compact', 'review']) }));
    renderWithProviders(<Box initial="/" hasAttachments />);
    await screen.findByRole('textbox');
    expect(keys()).toBe('↵Tab補全');
    press('Enter');
    press('Enter', { metaKey: true });
    const completed = { text: '/compact ', caret: 9 };
    expect(put.mock.calls).toEqual([[completed], [completed]]);
    expect(run).not.toHaveBeenCalled();
    press('ArrowDown');
    expect(keys()).toBe('↵執行Tab補全');
    press('Enter');
    expect(run).toHaveBeenLastCalledWith('/review');
    fireEvent.change(screen.getByRole('textbox'), { target: { value: '/c' } });
    expect(keys()).toBe('↵執行Tab補全');
    press('Enter');
    expect(run).toHaveBeenLastCalledWith('/compact');
    expect(put).toHaveBeenCalledTimes(2);
  });

  it('runs the first command on Enter behind a `/` alone', async () => {
    await mount('/', 'compact', 'review');
    expect(keys()).toBe('↵執行Tab補全');
    press('Enter');
    expect(run).toHaveBeenCalledExactlyOnceWith('/compact');
  });

  it('sends a name typed whole on Enter, whatever else starts with it', async () => {
    await mount('/review', 'review-pr', 'review');
    expect(highlighted()).toBe('/review');
    press('Enter');
    expect(run).toHaveBeenLastCalledWith('/review');
    // A pointer that happens to be there chooses nothing for Enter, and its row says so.
    const other = rows()[1] as HTMLElement;
    fireEvent.mouseMove(other, { screenX: 1, movementX: 1 });
    fireEvent.mouseMove(other, { screenX: 9, movementX: 8 });
    expect(highlighted()).toBe('/review-pr');
    expect(keys()).toBe('Tab補全');
    press('Enter');
    expect(run).toHaveBeenLastCalledWith('/review');
    // The arrows do.
    press('ArrowUp');
    press('ArrowDown');
    expect(highlighted()).toBe('/review-pr');
    press('Enter');
    expect(run).toHaveBeenLastCalledWith('/review-pr');
    expect(put).not.toHaveBeenCalled();
  });

  it('chooses afresh for the next command, whatever was chosen for the last one', async () => {
    await mount('/commit', 'commit', 'commit-push-pr', ...THIRTY);
    const type = (value: string) =>
      fireEvent.change(screen.getByRole('textbox'), { target: { value } });
    press('ArrowDown');
    press('Enter');
    expect(run).toHaveBeenLastCalledWith('/commit-push-pr');
    // Sent, the box is empty; the name typed whole again is the one that goes.
    type('');
    type('/commit');
    expect(highlighted()).toBe('/commit');
    press('Enter');
    expect(run).toHaveBeenLastCalledWith('/commit');
    // So it is with other words in between.
    press('ArrowDown');
    type('/commit-');
    type('/commit');
    press('Enter');
    expect(run).toHaveBeenLastCalledWith('/commit');
    // And after a pointer that moved onto a row out of sight from the top.
    type('/c');
    const far = rows()[25] as HTMLElement;
    listed().scrollTop = 400;
    fireEvent.mouseMove(far, { screenX: 1, movementX: 1 });
    fireEvent.mouseMove(far, { screenX: 9, movementX: 8 });
    expect(highlighted()).toBe('/c23');
    type('');
    type('/c');
    expect(highlighted()).toBe('/commit');
    expect(listed().scrollTop).toBe(0);
    press('Enter');
    expect(run).toHaveBeenLastCalledWith('/commit');
  });

  it('sends one the app answers itself, though the list has only another like it', async () => {
    await mount('/usage', 'tools:usage-report');
    press('Enter');
    expect(run).toHaveBeenCalledWith('/usage');
  });

  it('finds a plugin’s skill by its own name', async () => {
    await mount('/brain', 'compact', 'powers:brainstorm');
    expect(rows().map(nameOf)).toEqual(['/powers:brainstorm']);
    press('Enter');
    expect(run).toHaveBeenCalledWith('/powers:brainstorm');
  });

  it('lists every command, keeps the highlighted one in view and its words beside it', async () => {
    await mount('/', ...THIRTY);
    expect(rows()).toHaveLength(30);
    for (let step = 0; step < 12; step += 1) press('ArrowDown');
    expect(highlighted()).toBe('/c12');
    // Twelve rows fit: the thirteenth moves the list by one.
    expect(listed().scrollTop).toBe(24);
    expect(rowTopOf('about c12')).toBe('264px');
    for (let step = 0; step < 13; step += 1) press('ArrowUp');
    expect(highlighted()).toBe('/c29');
    expect(listed().scrollTop).toBe(432);
    expect(rowTopOf('about c29')).toBe('264px');
  });

  it('tells a screen reader which command the keys act on, and what it is for', async () => {
    await mount('/co', 'compact', 'context');
    const box = screen.getByRole('textbox');
    expect(box).toHaveAttribute('aria-expanded', 'true');
    expect(box).toHaveAttribute('aria-controls', screen.getByRole('listbox').id);
    press('ArrowDown');
    const row = screen.getByRole('option', { name: '/context', selected: true });
    expect(box).toHaveAttribute('aria-activedescendant', row.id);
    expect(row).toHaveAccessibleDescription('about context');
    fireEvent.change(box, { target: { value: 'co' } });
    expect(screen.queryByRole('listbox')).toBeNull();
    expect(box).not.toHaveAttribute('aria-expanded');
    expect(box).not.toHaveAttribute('aria-activedescendant');
  });

  it('starts from the top again when other words are typed', async () => {
    await mount('/', ...THIRTY);
    press('ArrowUp');
    expect(highlighted()).toBe('/c29');
    fireEvent.change(screen.getByRole('textbox'), { target: { value: '/c' } });
    expect(highlighted()).toBe('/c0');
    expect(listed().scrollTop).toBe(0);
  });
});
