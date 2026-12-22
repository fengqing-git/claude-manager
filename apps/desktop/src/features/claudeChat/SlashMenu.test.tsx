import { act, fireEvent, screen } from '@testing-library/react';
import { useState } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { patchChat, showChat } from './chatTestKit';
import { SlashMenu, useSlashMenu } from './SlashMenu';

const TAB = 'tab';
const put = vi.fn();
const taken = vi.fn();

const named = (names: readonly string[]) =>
  names.map((name) => ({ name, description: `about ${name}` }));

/** A box holding `initial`, the caret at its end; `taken` hears whether the menu took a key. */
function Box({ initial }: { initial: string }) {
  const [text, setText] = useState(initial);
  const slash = useSlashMenu(TAB, text, text.length);
  return (
    <>
      <textarea
        aria-label="box"
        value={text}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => taken(slash.onKeyDown(event, put))}
      />
      <SlashMenu slash={slash} onPick={put} />
    </>
  );
}

const THIRTY = Array.from({ length: 30 }, (_, index) => `c${index}`);

const press = (key: string) => fireEvent.keyDown(screen.getByRole('textbox'), { key });
const rows = () => screen.getAllByRole('button');
const highlighted = () => rows().find((row) => row.hasAttribute('data-active'))?.textContent;
const listed = () => rows()[0]?.parentElement as HTMLElement;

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
  it('sends a name typed whole on Enter, whatever else starts with it', async () => {
    await mount('/review', 'review-pr', 'review');
    expect(highlighted()).toBe('/review');
    press('Enter');
    expect(taken).toHaveBeenLastCalledWith(false);
    // A pointer that happens to be there chooses nothing for the keyboard.
    const other = rows()[1] as HTMLElement;
    fireEvent.mouseMove(other, { screenX: 1, movementX: 1 });
    fireEvent.mouseMove(other, { screenX: 9, movementX: 8 });
    expect(highlighted()).toBe('/review-pr');
    press('Enter');
    expect(taken).toHaveBeenLastCalledWith(false);
    expect(put).not.toHaveBeenCalled();
    // The arrows do.
    press('ArrowUp');
    press('ArrowDown');
    expect(highlighted()).toBe('/review-pr');
    press('Enter');
    expect(put).toHaveBeenCalledWith({ text: '/review-pr ', caret: 11 });
  });

  it('sends one the app answers itself, though the list has only another like it', async () => {
    await mount('/usage', 'tools:usage-report');
    press('Enter');
    expect(taken).toHaveBeenLastCalledWith(false);
    expect(put).not.toHaveBeenCalled();
  });

  it('finds a plugin’s skill by its own name', async () => {
    await mount('/brain', 'compact', 'powers:brainstorm');
    expect(rows().map((row) => row.textContent)).toEqual(['/powers:brainstorm']);
    press('Enter');
    expect(put).toHaveBeenCalledWith({ text: '/powers:brainstorm ', caret: 19 });
  });

  it('lists every command, keeps the highlighted one in view and its words beside it', async () => {
    await mount('/', ...THIRTY);
    expect(rows()).toHaveLength(30);
    for (let step = 0; step < 12; step += 1) press('ArrowDown');
    expect(highlighted()).toBe('/c12');
    // Twelve rows fit: the thirteenth moves the list by one.
    expect(listed().scrollTop).toBe(24);
    expect(screen.getByText('about c12')).toHaveStyle({ top: '264px' });
    for (let step = 0; step < 13; step += 1) press('ArrowUp');
    expect(highlighted()).toBe('/c29');
    expect(listed().scrollTop).toBe(432);
    expect(screen.getByText('about c29')).toHaveStyle({ top: '264px' });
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
