import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { vi } from 'vitest';
import type { DeskNotice } from '@/ipc/types';
import { NoticeApp } from '../NoticeApp';
import { FakeShell } from './fakeShell';

// The window as its tests use it, with fake timers on.

/** Lets `ms` pass, a little at a time, so what one timer brings about can start the next. */
export async function pass(ms: number): Promise<void> {
  for (let left = ms; left >= 0; left -= 100) {
    await act(() => vi.advanceTimersByTimeAsync(Math.min(left, 100)));
  }
}

/** Once the last change has come to rest, and presses count again. */
export const settle = () => pass(1000);

export function show(notices: DeskNotice[]) {
  const shell = new FakeShell(notices);
  return { shell, ...render(<NoticeApp shell={shell} look={shell.look} />) };
}

/** The window with `notices`, on screen long enough for presses to count. */
export async function open(notices: DeskNotice[]) {
  const view = show(notices);
  await settle();
  return view;
}

/** What stands on the cards; the words for a screen reader are elsewhere. */
export const onCards = () => within(screen.getByRole('region', { name: '通知' }));

export const button = (name: string | RegExp) => screen.getByRole('button', { name });

export const hasButton = (name: string | RegExp) => screen.queryByRole('button', { name }) !== null;

export const field = (name: string) => screen.getByRole('textbox', { name });

export const type = (name: string, value: string) =>
  fireEvent.change(field(name), { target: { value } });

/** A finger's press on whatever has that name now. */
export function tap(element: Element): void {
  fireEvent.pointerDown(element);
  fireEvent.mouseDown(element);
  fireEvent.click(element);
}

/** The press, and what it brings about at once. */
export async function press(name: string | RegExp): Promise<void> {
  tap(button(name));
  await pass(0);
}

/** A press in a field: the shell gives the keyboard, the page the focus. */
export function enter(name: string): HTMLElement {
  const input = field(name);
  fireEvent.pointerDown(input);
  act(() => input.focus());
  return input;
}

export const answersIn = (shell: FakeShell) =>
  shell
    .callsOf('chat.command')
    .map((params) => (params as { action: { answer: unknown } }).action.answer);
