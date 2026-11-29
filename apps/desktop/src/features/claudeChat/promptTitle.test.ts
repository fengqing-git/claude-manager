import { describe, expect, it } from 'vitest';
import { promptTitle, TITLE_LIMIT } from './promptTitle';

const cases: readonly [string, string, string | null, boolean?][] = [
  [
    'typed words after a paste name it, not the paste’s tag',
    '<pasted_content id="b191">\nerror: cannot find module \'x\'\n    at load (index.js:3)\n</pasted_content>\n幫我看這個錯誤',
    '幫我看這個錯誤',
  ],
  [
    'the screenshot’s paste alone: its first line',
    '<pasted_content id="b191">\nerror: cannot find module \'x\'\n</pasted_content>',
    "error: cannot find module 'x'",
  ],
  [
    'typed words before a paste',
    'Before this <pasted_content id="3">x</pasted_content>',
    'Before this',
  ],
  [
    'a paste that never closes',
    '<pasted_content id="x">\nfirst pasted line\nmore',
    'first pasted line',
  ],
  [
    'markup inside a paste is not a title',
    '<pasted_content id="1"><?xml version="1.0"?>\n<root>\n  <name>Widget</name>\n</root></pasted_content>',
    'Widget',
  ],
  [
    'a pasted document is read line by line',
    '<pasted_content id="4"><root>\n  <name>Widget</name>\n</root></pasted_content>',
    'Widget',
  ],
  ['a blank paste says it was pasted', '<pasted_content id="2">\n \n</pasted_content>', null, true],
  [
    'a reminder before the words',
    '<system-reminder>Be careful</system-reminder>\nFix the build',
    'Fix the build',
  ],
  [
    'a slash command alone',
    '<command-name>/review</command-name>\n<command-message>review</command-message>\n<command-args>12</command-args>',
    null,
  ],
  ['a local command’s output', '<local-command-stdout>ok</local-command-stdout>', null],
  ['shell input and output', '<bash-input>ls</bash-input><bash-stdout>a b</bash-stdout>', null],
  ['image markers', '[Image #1] [Image #2]\nwhat is this?', 'what is this?'],
  ['an image alone', '[Image #1]', null],
  ['a pasted-text marker', '[Pasted text #1 +42 lines] explain this', 'explain this'],
  ['a slash command line first', '/model opus\nRefactor the parser', 'Refactor the parser'],
  ['a path is not a command', '/Users/me/app is broken', '/Users/me/app is broken'],
  [
    'a tag-shaped block first',
    '<context>\nsome notes\n</context>\nSummarize the notes',
    'Summarize the notes',
  ],
  ['a lone tag first', '<br/>Hello there', 'Hello there'],
  ['a closing tag on its own line', '</div>\nnext line', 'next line'],
  ['lines without words', '---\n***\nReal title', 'Real title'],
  ['blanks squeezed', '  修正登入錯誤  \n第二行', '修正登入錯誤'],
  ['Windows line ends', '\r\nfirst\r\nsecond', 'first'],
  ['tags inside a sentence stay', 'why is <div> not centered', 'why is <div> not centered'],
  ['nothing at all', '   \n  ', null],
];

describe('a first message’s title', () => {
  it.each(cases)('%s', (_, text, title, isPasteOnly = false) => {
    expect(promptTitle(text)).toEqual({ title, isPasteOnly });
  });

  it('keeps at most the title limit', () => {
    const long = 'a'.repeat(TITLE_LIMIT + 50);
    expect(promptTitle(long).title).toHaveLength(TITLE_LIMIT);
  });
});

describe('a huge first message', () => {
  it('is titled quickly from its start', () => {
    const text = `Fix the parser ${'<bash-input>'.repeat(200_000)}`;
    const started = performance.now();
    expect(promptTitle(text).title?.startsWith('Fix the parser')).toBe(true);
    expect(performance.now() - started).toBeLessThan(500);
  });
});
