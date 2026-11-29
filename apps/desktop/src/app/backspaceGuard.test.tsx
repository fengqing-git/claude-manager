import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { takesBackspace, useBackspaceGuard } from './backspaceGuard';

function Guarded() {
  useBackspaceGuard();
  return (
    <div>
      <p data-testid="text">Some words</p>
      <input data-testid="field" />
      <input data-testid="number" type="number" />
      <input data-testid="readonly-field" readOnly />
      <input data-testid="checkbox" type="checkbox" />
      <textarea data-testid="composer" />
      <textarea data-testid="draft" readOnly />
      <textarea data-testid="terminal" className="xterm-helper-textarea" />
      <div data-testid="editor" contentEditable suppressContentEditableWarning>
        <span data-testid="inside">rich</span>
      </div>
      <div contentEditable suppressContentEditableWarning>
        <span contentEditable={false} data-testid="not-editable">
          chip
        </span>
      </div>
      <button data-testid="button" type="button">
        Go
      </button>
    </div>
  );
}

function press(element: Element, init: KeyboardEventInit = {}): boolean {
  const event = new KeyboardEvent('keydown', {
    key: 'Backspace',
    bubbles: true,
    cancelable: true,
    ...init,
  });
  element.dispatchEvent(event);
  return event.defaultPrevented;
}

describe('Backspace outside text', () => {
  it('stays with text fields, editors, and the terminal', () => {
    const view = render(<Guarded />);
    for (const id of ['field', 'number', 'composer', 'terminal', 'inside']) {
      expect(press(view.getByTestId(id)), id).toBe(false);
      expect(press(view.getByTestId(id), { shiftKey: true }), id).toBe(false);
    }
    view.unmount();
  });

  it('never goes back or forward a page from anywhere else', () => {
    const view = render(<Guarded />);
    for (const id of ['text', 'readonly-field', 'checkbox', 'draft', 'not-editable', 'button']) {
      expect(press(view.getByTestId(id)), id).toBe(true);
      expect(press(view.getByTestId(id), { shiftKey: true }), id).toBe(true);
    }
    expect(press(document.body)).toBe(true);
    view.unmount();
  });

  it('leaves other keys and modified Backspace alone', () => {
    const view = render(<Guarded />);
    const button = view.getByTestId('button');
    expect(press(button, { key: 'Delete' })).toBe(false);
    expect(press(button, { key: 'a' })).toBe(false);
    for (const modifier of ['metaKey', 'ctrlKey', 'altKey'] as const) {
      expect(press(button, { [modifier]: true }), modifier).toBe(false);
    }
    view.unmount();
  });

  it('sees a disabled field as one that takes no text', () => {
    const field = document.createElement('input');
    field.disabled = true;
    expect(takesBackspace(field)).toBe(false);
    expect(takesBackspace(null)).toBe(false);
  });

  it('stops guarding once the app is gone', () => {
    const view = render(<Guarded />);
    view.unmount();
    expect(press(document.body)).toBe(false);
  });
});
