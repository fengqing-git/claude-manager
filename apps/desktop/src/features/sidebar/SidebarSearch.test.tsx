import { act, fireEvent, screen } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { isBrowsingConversations } from '@/features/terminal/listFocus';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SidebarSearch } from './SidebarSearch';

const QUERY = '登入';

function Search({ onLeave }: { onLeave: () => void }) {
  const [value, setValue] = useState(QUERY);
  return <SidebarSearch value={value} onChange={setValue} onLeave={onLeave} />;
}

async function show() {
  const onLeave = vi.fn();
  const rendered = renderWithProviders(<Search onLeave={onLeave} />);
  const field = await screen.findByRole('searchbox', { name: '搜尋對話' });
  act(() => field.focus());
  return { ...rendered, onLeave, field };
}

describe('the search over the conversation list', () => {
  it.each([
    ['said to be composing', { isComposing: true }],
    // WebKit tells the key that ends a composition by its keyCode alone.
    ['told by the keyCode alone', { keyCode: 229 }],
  ])('leaves the keys that choose a candidate to the input method: %s', async (_, init) => {
    const { field, onLeave } = await show();
    for (const key of ['ArrowDown', 'Enter', 'Escape']) fireEvent.keyDown(field, { key, ...init });
    expect(onLeave).not.toHaveBeenCalled();
    expect(field).toHaveValue(QUERY);
  });

  it('goes on into the list with ↓ and Return, and clears with Escape', async () => {
    const { user, field, onLeave } = await show();
    await user.keyboard('{ArrowDown}');
    expect(onLeave).toHaveBeenCalledTimes(1);
    await user.keyboard('{Enter}');
    expect(onLeave).toHaveBeenCalledTimes(2);
    await user.keyboard('{Escape}');
    expect(field).toHaveValue('');
    // With nothing searched for, Return has nothing to go on to.
    await user.keyboard('{Enter}');
    expect(onLeave).toHaveBeenCalledTimes(2);
  });

  it('keeps the keyboard from a conversation that comes up while the person types', async () => {
    const { field } = await show();
    expect(field).toHaveFocus();
    expect(isBrowsingConversations()).toBe(true);
  });
});
