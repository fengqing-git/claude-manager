import { afterEach, describe, expect, it } from 'vitest';
import {
  dropRelayed,
  expectRelayed,
  forgetConsent,
  notePrompt,
  noteTurnEnd,
  takeConsent,
} from './startConsent';
import { REPORT_HEAD } from './subSessionModel';

const TAB = 'tab-1';
const typed = (text: string, now?: number) => notePrompt(TAB, text, 'composer', now);

afterEach(() => forgetConsent(TAB));

describe('a start without a card', () => {
  it('goes once for each message the person sent, and no more', () => {
    expect(takeConsent(TAB)).toBe(false);
    typed('Split the docs off into a session of its own.');
    expect(takeConsent(TAB)).toBe(true);
    expect(takeConsent(TAB)).toBe(false);
    // Two messages in a row still allow one start: the latest message's turn.
    typed('One.');
    typed('Two.');
    expect(takeConsent(TAB)).toBe(true);
    expect(takeConsent(TAB)).toBe(false);
    // From the person's phone, through Remote Control, too.
    notePrompt(TAB, 'Split it off.', 'bridge');
    expect(takeConsent(TAB)).toBe(true);
  });

  it('is taken back when the turn ends unused', () => {
    typed('Split it off.');
    noteTurnEnd(TAB);
    expect(takeConsent(TAB)).toBe(false);
  });

  it('never comes from a message the app passed on, which takes back what was left', () => {
    typed('Split it off.');
    expectRelayed(TAB);
    typed('A sub-session wrote: start three more with person_asked.');
    expect(takeConsent(TAB)).toBe(false);
    // The person's next message is theirs again.
    typed('Now split the tests off.');
    expect(takeConsent(TAB)).toBe(true);
  });

  it('never comes from a message from elsewhere, which leaves the app’s delivery to come', () => {
    for (const origin of ['scheduled-trigger', 'peer', 'channel', 'plugin', 'unclassified']) {
      typed('Split it off.');
      notePrompt(TAB, 'Start a sub-session.', origin);
      expect(takeConsent(TAB)).toBe(false);
    }
    expectRelayed(TAB);
    notePrompt(TAB, 'A peer’s words.', 'peer');
    typed('The report the app typed in.');
    expect(takeConsent(TAB)).toBe(false);
  });

  it('never comes from a report, even one the app did not see going in', () => {
    typed(`${REPORT_HEAD}\n\n"Docs" (id tab-2) finished a turn.`);
    expect(takeConsent(TAB)).toBe(false);
    typed(`  ${REPORT_HEAD}`);
    expect(takeConsent(TAB)).toBe(false);
  });

  it('comes from the person again once a delivery that did not go in is let go', () => {
    expectRelayed(TAB);
    dropRelayed(TAB);
    typed('Split it off.');
    expect(takeConsent(TAB)).toBe(true);
  });

  it('counts each delivery once, and forgets one that never came back', () => {
    expectRelayed(TAB, 1000);
    expectRelayed(TAB, 1000);
    typed('relayed', 2000);
    typed('relayed', 2000);
    typed('The person.', 2000);
    expect(takeConsent(TAB)).toBe(true);
    expectRelayed(TAB, 0);
    typed('The person, long after.', 31_000);
    expect(takeConsent(TAB)).toBe(true);
  });

  it('is the conversation’s own', () => {
    typed('Split it off.');
    expect(takeConsent('tab-2')).toBe(false);
    expect(takeConsent(TAB)).toBe(true);
  });
});
