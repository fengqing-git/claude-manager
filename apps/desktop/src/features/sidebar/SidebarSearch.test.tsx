import { act, fireEvent, screen } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { isBrowsingConversations } from '@/features/terminal/listFocus';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SidebarSearch } from './SidebarSearch';

const QUERY = '登入';

function Search({ onLeave, onOpen }: { onLeave: () => void; onOpen: () => void }) {
  const [value, setValue] = useState(QUERY);
  return <SidebarSearch value={value} onChange={setValue} onLeave={onLeave} onOpen={onOpen} />;
}

async function show() {
  const [onLeave, onOpen] = [vi.fn(), vi.fn()];
  const rendered = renderWithProviders(<Search onLeave={onLeave} onOpen={onOpen} />);
  const field = await screen.findByRole('searchbox', { name: '搜尋對話' });
  act(() => field.focus());
  return { ...rendered, onLeave, onOpen, field };
}

describe('the search over the conversation list', () => {
  it.each([
    ['said to be composing', { isComposing: true }],
    // WebKit tells the key that ends a composition by its keyCode alone.
    ['told by the keyCode alone', { keyCode: 229 }],
  ])('leaves the keys that choose a candidate to the input method: %s', async (_, init) => {
    const { field, onLeave, onOpen } = await show();
    for (const key of ['ArrowDown', 'Enter', 'Escape']) fireEvent.keyDown(field, { key, ...init });
    expect(onLeave).not.toHaveBeenCalled();
    expect(onOpen).not.toHaveBeenCalled();
    expect(field).toHaveValue(QUERY);
  });

  it('goes on into the list with ↓, opens what was found with Return, clears with Escape', async () => {
    const { user, field, onLeave, onOpen } = await show();
    await user.keyboard('{ArrowDown}');
    expect(onLeave).toHaveBeenCalledTimes(1);
    expect(onOpen).not.toHaveBeenCalled();
    fireEvent.keyDown(field, { key: 'Enter' });
    // Held down, it opens no more than one.
    fireEvent.keyDown(field, { key: 'Enter', repeat: true });
    expect(onOpen).toHaveBeenCalledTimes(1);
    expect(onLeave).toHaveBeenCalledTimes(1);
    await user.keyboard('{Escape}');
    expect(field).toHaveValue('');
  });

  it('keeps the keyboard from a conversation that comes up while the person types', async () => {
    const { field } = await show();
    expect(field).toHaveFocus();
    expect(isBrowsingConversations()).toBe(true);
  });
});
