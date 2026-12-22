import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useLayoutEffect, useRef, useState } from 'react';
import { Button, MenuTrigger } from 'react-aria-components';
import { afterEach, expect, it, vi } from 'vitest';
import { Menu, MenuItem } from '@/ui/Menu';
import { CONVERSATION_FIELD_ATTRIBUTE } from './listFocus';
import { requestTerminalFocus, subscribeTerminalFocus } from './terminalFocus';

function Terminal({ id, handoff }: { id: string; handoff: boolean }) {
  const input = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    const element = input.current;
    if (!element || !handoff) return;
    return subscribeTerminalFocus(id, element, () => element.focus());
  }, [id, handoff]);
  return <textarea ref={input} aria-label={`${id} terminal`} />;
}

function Menus({ handoff = true, ready = false }: { handoff?: boolean; ready?: boolean }) {
  const [tab, setTab] = useState<string | null>(null);
  const open = (id: string) => {
    const origin = document.activeElement;
    setTab(id);
    if (handoff) requestTerminalFocus(id, origin);
  };
  return (
    <>
      <MenuTrigger>
        <Button>More actions</Button>
        <Menu aria-label="More actions">
          <MenuItem onAction={() => open('Claude')}>New Claude</MenuItem>
          <MenuItem onAction={() => open('Shell')}>New Shell</MenuItem>
        </Menu>
      </MenuTrigger>
      <button type="button">Another control</button>
      {tab && <Terminal id={tab} handoff={handoff} />}
      <span>{ready ? 'Ready' : 'Starting'}</span>
    </>
  );
}

afterEach(() => {
  document.dispatchEvent(new Event('pointerdown', { bubbles: true }));
});

it('the real Menu restores its trigger when no terminal focus handoff was requested', async () => {
  const user = userEvent.setup();
  render(<Menus handoff={false} />);
  await user.click(screen.getByRole('button', { name: 'More actions' }));
  await user.click(await screen.findByRole('menuitem', { name: 'New Shell' }));
  await waitFor(() => expect(screen.getByRole('button', { name: 'More actions' })).toHaveFocus());
  expect(screen.getByRole('textbox', { name: 'Shell terminal' })).not.toHaveFocus();
});

it.each(['Claude', 'Shell'])(
  'new %s tabs take focus after the real Menu closes and accept typing directly',
  async (kind) => {
    const user = userEvent.setup();
    render(<Menus />);
    await user.click(screen.getByRole('button', { name: 'More actions' }));
    await user.click(await screen.findByRole('menuitem', { name: `New ${kind}` }));
    const terminal = screen.getByRole('textbox', { name: `${kind} terminal` });
    await waitFor(() => expect(terminal).toHaveFocus());
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    await user.keyboard('echo fixture_nonce');
    expect(terminal).toHaveValue('echo fixture_nonce');
  },
);

it('a later Ready rerender does not steal focus from a control chosen during boot', async () => {
  const user = userEvent.setup();
  const view = render(<Menus />);
  await user.click(screen.getByRole('button', { name: 'More actions' }));
  await user.click(await screen.findByRole('menuitem', { name: 'New Shell' }));
  await waitFor(() => expect(screen.getByRole('textbox')).toHaveFocus());
  const other = screen.getByRole('button', { name: 'Another control' });
  await user.click(other);
  view.rerender(<Menus ready />);
  await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
  expect(other).toHaveFocus();
});

it('a new pointer action cancels an intent while its closing menu is still mounted', async () => {
  const overlay = document.createElement('div');
  overlay.setAttribute('role', 'menu');
  const origin = document.createElement('button');
  overlay.append(origin);
  const terminal = document.createElement('textarea');
  document.body.append(overlay, terminal);
  const focus = vi.fn(() => terminal.focus());
  const stop = subscribeTerminalFocus('pending', terminal, focus);
  requestTerminalFocus('pending', origin);
  document.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  overlay.remove();
  await act(async () => {
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
  });
  expect(focus).not.toHaveBeenCalled();
  stop();
  terminal.remove();
});

it('one that comes up leaves the keyboard in the list’s search until asked for', async () => {
  const search = document.createElement('input');
  search.setAttribute(CONVERSATION_FIELD_ATTRIBUTE, '');
  const terminal = document.createElement('textarea');
  document.body.append(search, terminal);
  search.focus();
  const stop = subscribeTerminalFocus('shown', terminal, () => terminal.focus());
  await Promise.resolve();
  await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
  expect(search).toHaveFocus();
  requestTerminalFocus('shown');
  await waitFor(() => expect(terminal).toHaveFocus());
  stop();
  search.remove();
  terminal.remove();
});

it('one out of sight asks for nothing, so the one on screen still gets the keyboard', async () => {
  const hidden = document.createElement('textarea');
  const shown = document.createElement('textarea');
  document.body.append(hidden, shown);
  const focusHidden = vi.fn();
  const stopHidden = subscribeTerminalFocus('hidden', hidden, focusHidden, () => false);
  const stopShown = subscribeTerminalFocus('shown', shown, () => shown.focus());
  await waitFor(() => expect(shown).toHaveFocus());
  expect(focusHidden).not.toHaveBeenCalled();
  stopHidden();
  stopShown();
  hidden.remove();
  shown.remove();
});

it('unmount cancels late focus and a new tab request replaces the older request', async () => {
  const one = document.createElement('textarea');
  const two = document.createElement('textarea');
  document.body.append(one, two);
  const first = vi.fn(() => one.focus());
  const second = vi.fn(() => two.focus());
  const stopOne = subscribeTerminalFocus('one', one, first);
  const stopTwo = subscribeTerminalFocus('two', two, second);
  requestTerminalFocus('one');
  requestTerminalFocus('two');
  stopOne();
  await waitFor(() => expect(two).toHaveFocus());
  expect(first).not.toHaveBeenCalled();
  stopTwo();
  one.remove();
  two.remove();
});
