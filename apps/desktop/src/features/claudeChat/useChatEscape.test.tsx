import { act, fireEvent, render } from '@testing-library/react';
import { useEffect, useRef } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { escapeChat } from './chatActions';
import { INITIAL_CHAT } from './chatModel';
import { useChatStore } from './chatStore';
import { actAsViewer } from './chatTestKit';
import { useHistoryStore } from './history/historyStore';
import { registerMessageBox } from './kit/messageBox';
import { useChatEscape } from './useChatEscape';

vi.mock('./chatActions', () => ({ escapeChat: vi.fn(() => true) }));

const TAB = 'tab';

function Panel() {
  const root = useRef<HTMLElement>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  useChatEscape(TAB, root);
  useEffect(() => (box.current ? registerMessageBox(TAB, box.current) : undefined), []);
  return (
    <section ref={root} aria-label="chat">
      <textarea ref={box} aria-label="box" />
      <textarea aria-label="task box" />
      <div role="menu" tabIndex={-1} aria-label="menu" />
      <div role="listbox" tabIndex={-1} aria-label="list" />
      <div role="dialog" tabIndex={-1} aria-label="dialog" />
      <div role="alertdialog" tabIndex={-1} aria-label="alert" />
      <aside aria-label="panel">
        <button type="button">inside</button>
      </aside>
    </section>
  );
}

const press = (target: Element, init: KeyboardEventInit = {}) => {
  const event = new KeyboardEvent('keydown', {
    key: 'Escape',
    bubbles: true,
    cancelable: true,
    ...init,
  });
  target.dispatchEvent(event);
  return event;
};

function mount() {
  const view = render(<Panel />);
  const box = view.getByRole('textbox', { name: 'box' });
  return { ...view, box };
}

beforeEach(() => {
  actAsViewer();
  vi.mocked(escapeChat).mockClear().mockReturnValue(true);
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat' } } });
  useHistoryStore.setState({ tabs: {} });
});
afterEach(() => {
  delete (Element.prototype as Partial<Element>).checkVisibility;
});

describe('Esc in the chat panel', () => {
  it('goes to the session from the box and from nowhere, and is marked handled', () => {
    const { box } = mount();
    expect(press(box).defaultPrevented).toBe(true);
    expect(press(document.body).defaultPrevented).toBe(true);
    expect(escapeChat).toHaveBeenCalledTimes(2);
    expect(escapeChat).toHaveBeenCalledWith(TAB);
  });

  it('is left alone when there was nothing to refuse or stop', () => {
    const { box } = mount();
    vi.mocked(escapeChat).mockReturnValue(false);
    expect(press(box).defaultPrevented).toBe(false);
  });

  it('does nothing for a key something open took, a held key, or one that picks a candidate', () => {
    const { box } = mount();
    box.addEventListener('keydown', (event) => event.preventDefault(), { once: true });
    press(box);
    press(box, { repeat: true });
    press(box, { isComposing: true });
    press(box, { keyCode: 229 });
    press(box, { key: 'Enter' });
    expect(escapeChat).not.toHaveBeenCalled();
  });

  it('does nothing inside a menu, a list, a dialog or a side panel', () => {
    const { getByRole } = mount();
    for (const role of ['menu', 'listbox', 'dialog', 'alertdialog'] as const)
      press(getByRole(role));
    press(getByRole('button', { name: 'inside' }));
    expect(escapeChat).not.toHaveBeenCalled();
  });

  it('does nothing in a box beside the chat’s own, such as a crew task’s', () => {
    const { getByRole } = mount();
    const event = press(getByRole('textbox', { name: 'task box' }));
    expect(event.defaultPrevented).toBe(false);
    expect(escapeChat).not.toHaveBeenCalled();
  });

  it('does nothing outside the panel', () => {
    mount();
    const elsewhere = document.createElement('input');
    document.body.append(elsewhere);
    press(elsewhere);
    elsewhere.remove();
    expect(escapeChat).not.toHaveBeenCalled();
  });

  it('does nothing while the terminal shows, the panel is hidden, or a past session is read', () => {
    const { box } = mount();
    act(() => useChatStore.getState().showPane(TAB, 'terminal'));
    press(box);
    act(() => useChatStore.getState().showPane(TAB, 'chat'));

    Element.prototype.checkVisibility = () => false;
    press(box);
    delete (Element.prototype as Partial<Element>).checkVisibility;

    useHistoryStore.setState({
      tabs: { [TAB]: { preview: { requestId: 'r' } } as never },
    });
    press(box);
    expect(escapeChat).not.toHaveBeenCalled();
  });

  it('stops listening once the panel is gone', () => {
    const { unmount } = mount();
    unmount();
    fireEvent.keyDown(document.body, { key: 'Escape' });
    expect(escapeChat).not.toHaveBeenCalled();
  });
});
