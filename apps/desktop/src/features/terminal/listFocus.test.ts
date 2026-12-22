import { afterEach, describe, expect, it } from 'vitest';
import {
  CONVERSATION_FIELD_ATTRIBUTE,
  CONVERSATION_LIST_ATTRIBUTE,
  isBrowsingConversations,
} from './listFocus';

function list(): { row: HTMLElement; outside: HTMLElement } {
  document.body.innerHTML = `
    <div ${CONVERSATION_LIST_ATTRIBUTE}><div role="row" tabindex="-1"></div></div>
    <textarea></textarea>`;
  return {
    row: document.querySelector('[role="row"]') as HTMLElement,
    outside: document.querySelector('textarea') as HTMLElement,
  };
}

afterEach(() => {
  document.body.innerHTML = '';
});

describe('moving through the conversation list', () => {
  it('is the keyboard on one of its rows', () => {
    const { row } = list();
    row.setAttribute('data-focus-visible', 'true');
    row.focus();
    expect(isBrowsingConversations()).toBe(true);
  });

  it('is not a row a click put the focus on', () => {
    const { row } = list();
    row.focus();
    expect(isBrowsingConversations()).toBe(false);
  });

  it('is not anything outside the list', () => {
    const { outside } = list();
    outside.setAttribute('data-focus-visible', 'true');
    outside.focus();
    expect(isBrowsingConversations()).toBe(false);
  });
});

describe('typing in one of the list’s own fields', () => {
  it('counts for as long as the field has the keyboard, wherever it lies', () => {
    const { outside } = list();
    outside.setAttribute(CONVERSATION_FIELD_ATTRIBUTE, '');
    expect(isBrowsingConversations()).toBe(false);
    outside.focus();
    expect(isBrowsingConversations()).toBe(true);
    outside.blur();
    expect(isBrowsingConversations()).toBe(false);
  });
});
