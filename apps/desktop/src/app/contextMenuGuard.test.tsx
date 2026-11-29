import { render } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { allowsNativeMenu, useContextMenuGuard } from './contextMenuGuard';

function Guarded() {
  useContextMenuGuard();
  return (
    <div>
      <p data-testid="text">Some words to select</p>
      <input data-testid="field" />
      <input data-testid="checkbox" type="checkbox" />
      <textarea data-testid="terminal" className="xterm-helper-textarea" />
      <div data-testid="editor" contentEditable suppressContentEditableWarning>
        <span data-testid="inside">rich</span>
      </div>
      <button data-testid="button" type="button">
        Go
      </button>
      <button type="button" data-testid="own" onContextMenu={(event) => event.preventDefault()}>
        Menu
      </button>
    </div>
  );
}

function rightClick(element: Element): boolean {
  const event = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
  element.dispatchEvent(event);
  return event.defaultPrevented;
}

afterEach(() => window.getSelection()?.removeAllRanges());

describe('the right-click menu', () => {
  it('keeps the native menu in text fields, editors, and the terminal', () => {
    const view = render(<Guarded />);
    for (const id of ['field', 'terminal', 'inside']) {
      expect(rightClick(view.getByTestId(id)), id).toBe(false);
    }
    expect(rightClick(view.getByTestId('checkbox'))).toBe(true);
    view.unmount();
  });

  it('takes the browser menu away everywhere else, unless text is selected there', () => {
    const view = render(<Guarded />);
    const text = view.getByTestId('text');
    expect(rightClick(text)).toBe(true);
    expect(rightClick(view.getByTestId('button'))).toBe(true);

    const range = document.createRange();
    range.selectNodeContents(text);
    window.getSelection()?.addRange(range);
    expect(rightClick(text)).toBe(false);
    // A selection elsewhere doesn't bring the menu to an unrelated place.
    expect(rightClick(view.getByTestId('button'))).toBe(true);
    view.unmount();
  });

  it('leaves the app’s own menus to themselves', () => {
    const view = render(<Guarded />);
    expect(rightClick(view.getByTestId('own'))).toBe(true);
    expect(allowsNativeMenu(null, null)).toBe(false);
    view.unmount();
  });
});
