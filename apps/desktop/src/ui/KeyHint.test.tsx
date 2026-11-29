import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Button, MenuTrigger } from 'react-aria-components';
import { describe, expect, it } from 'vitest';
import { pretendPlatform } from '@/test/fixtures';
import { KeyHint } from './KeyHint';
import { Menu, MenuItem } from './Menu';

/** Each hint's text as written, without collapsing the gap between chords. */
function hints(container: ParentNode = document.body) {
  return Array.from(container.querySelectorAll('kbd'), (kbd) => kbd.textContent);
}

function renderHints() {
  return render(
    <>
      <KeyHint keys="⇧⌘F" />
      <KeyHint keys="Esc  ⌘⌫" />
    </>,
  );
}

async function openMenu() {
  const user = userEvent.setup();
  render(
    <MenuTrigger>
      <Button>Actions</Button>
      <Menu aria-label="Actions">
        <MenuItem id="restart" shortcut="⌥⌘R">
          Restart
        </MenuItem>
      </Menu>
    </MenuTrigger>,
  );
  await user.click(screen.getByRole('button', { name: 'Actions' }));
  return screen.findByRole('menuitem', { name: /Restart/ });
}

describe('KeyHint', () => {
  it('spells shortcuts out on Windows', () => {
    pretendPlatform('windows');
    renderHints();
    expect(hints()).toEqual(['Ctrl+Shift+F', 'Esc  Ctrl+Backspace']);
    expect(document.body.textContent).not.toMatch(/[⌘⇧⌥⌃⌫]/);
    for (const kbd of document.querySelectorAll('kbd')) {
      expect(kbd).toHaveAttribute('data-spelled', 'true');
    }
  });

  it('keeps the macOS symbols on macOS', () => {
    pretendPlatform('mac');
    renderHints();
    expect(hints()).toEqual(['⇧⌘F', 'Esc  ⌘⌫']);
    expect(document.body.textContent).not.toContain('Ctrl');
    for (const kbd of document.querySelectorAll('kbd')) {
      expect(kbd).not.toHaveAttribute('data-spelled');
    }
  });

  it('spells a menu item’s shortcut out on Windows', async () => {
    pretendPlatform('windows');
    const item = await openMenu();
    expect(hints(item)).toEqual(['Ctrl+Alt+R']);
    expect(within(item).queryByText('⌥⌘R')).toBeNull();
  });

  it('keeps a menu item’s shortcut as symbols on macOS', async () => {
    pretendPlatform('mac');
    const item = await openMenu();
    expect(hints(item)).toEqual(['⌥⌘R']);
    expect(within(item).queryByText('Ctrl+Alt+R')).toBeNull();
  });
});
