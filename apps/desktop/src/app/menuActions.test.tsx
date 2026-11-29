import { render } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { isMenuAction, MENU_ACTIONS } from './menuActions';
import { SHORTCUTS, triggerShortcut, useShortcuts } from './shortcuts';

function Bindings({ run }: { run: () => void }) {
  useShortcuts([{ shortcut: SHORTCUTS.newAccount, run }]);
  return null;
}

afterEach(() => {
  document.body.innerHTML = '';
});

describe('menu actions', () => {
  it('each name a keyboard shortcut of the same name', () => {
    for (const [action, shortcut] of Object.entries(MENU_ACTIONS)) {
      expect(SHORTCUTS[action as keyof typeof SHORTCUTS], action).toBe(shortcut);
    }
    expect(isMenuAction('newAccount')).toBe(true);
    expect(isMenuAction('toString')).toBe(false);
  });

  it('run what the shortcut runs on the current page, but not behind a dialog', () => {
    const run = vi.fn();
    const view = render(<Bindings run={run} />);
    expect(triggerShortcut(MENU_ACTIONS.newAccount)).toBe(true);
    expect(run).toHaveBeenCalledTimes(1);
    expect(triggerShortcut(MENU_ACTIONS.closeTab)).toBe(false);

    const dialog = document.createElement('div');
    dialog.setAttribute('aria-modal', 'true');
    document.body.append(dialog);
    expect(triggerShortcut(MENU_ACTIONS.newAccount)).toBe(false);
    expect(run).toHaveBeenCalledTimes(1);
    view.unmount();
  });
});
