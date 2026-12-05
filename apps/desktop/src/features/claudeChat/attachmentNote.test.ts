import { describe, expect, it } from 'vitest';
import { splitAttachedFiles, withAttachments, withoutAttachmentNote } from './attachmentNote';

const NOTE = `<cm-attachment-note>
Added by Claude Manager, not typed by the person; keep replying in their language.
The files listed above are the attachments: copies in a temporary folder cleared after 30 days; the originals stay on the person's computer.
Before reading one, check its size (bytes or lines). Don't read a large file whole: read the part you need, or extract it with a script, so it doesn't fill your context.
If you change a file, tell the person where the changed copy is.
</cm-attachment-note>`;

const A = '/home/claude/.cache/cm/attachments/1/a.pdf';
const B = '/home/claude/.cache/cm/attachments/2/shot.heic';

describe('withAttachments', () => {
  it('puts each path on a line of its own after the words, then the note', () => {
    expect(withAttachments('read these', [A, B])).toBe(`read these\n- ${A}\n- ${B}\n${NOTE}`);
    expect(withAttachments('', [A])).toBe(`- ${A}\n${NOTE}`);
  });

  it('adds nothing to a message without files', () => {
    expect(withAttachments('just words', [])).toBe('just words');
  });

  it('adds the note to words that already list attached files, as after a take-back', () => {
    const listed = `read these\n- ${A}`;
    expect(withAttachments(listed, [])).toBe(`${listed}\n${NOTE}`);
    expect(withAttachments(`- ${A}`, [])).toBe(`- ${A}\n${NOTE}`);
    expect(withAttachments(`- ${A}\nthen say what it is`, [])).toBe(
      `- ${A}\nthen say what it is\n${NOTE}`,
    );
  });

  it('adds it once, at the end, whatever the words already hold', () => {
    const listed = `read these\n- ${A}`;
    expect(withAttachments(listed, [B])).toBe(`${listed}\n- ${B}\n${NOTE}`);
    expect(withAttachments(`${listed}\n${NOTE}`, [])).toBe(`${listed}\n${NOTE}`);
    expect(withAttachments(`${listed}\n${NOTE}\nmore`, [])).toBe(`${listed}\nmore\n${NOTE}`);
  });

  it('leaves lists a person typed as they are', () => {
    for (const text of [
      '- milk\n- eggs',
      '- /etc/hosts\n- /home/claude/work/a.rs',
      '- /home/claude/.cache/cm/attachments/',
      `see ${A}`,
      `see - ${A}`,
      `- ${A} is the one I mean`,
      A,
    ]) {
      expect(withAttachments(text, []), text).toBe(text);
    }
  });
});

describe('withoutAttachmentNote', () => {
  const shown = `read these\n- ${A}`;
  const sent = `${shown}\n${NOTE}`;

  it('takes the note out and leaves the words and paths', () => {
    expect(withoutAttachmentNote(sent)).toBe(shown);
    // As the terminal's box leaves it, after pictures too.
    expect(withoutAttachmentNote(`${sent} `)).toBe(shown);
  });

  it('takes out each note of messages the daemon sent as one', () => {
    const first = withAttachments('one', [A]);
    const second = withAttachments('two', [B]);
    expect(withoutAttachmentNote(`${first}\n\n${second}\n\nthree`)).toBe(
      `one\n- ${A}\n\ntwo\n- ${B}\n\nthree`,
    );
  });

  it('takes out a note cut off part way', () => {
    for (let end = shown.length + 2; end < sent.length; end += 1) {
      expect(withoutAttachmentNote(sent.slice(0, end), true), sent.slice(0, end)).toBe(shown);
    }
    expect(withoutAttachmentNote(sent, true)).toBe(shown);
    expect(withoutAttachmentNote(shown.slice(0, -3), true)).toBe(shown.slice(0, -3));
  });

  it('leaves what a person typed', () => {
    const typed = [
      'what is <cm-attachment-note>?',
      'a line\n<cm-attachment-note>',
      'a line\n<cm-attachment-note>\nmine\n</cm-attachment-note>',
      `${NOTE} is what I saw`,
      `quoting it:\n${NOTE} and more`,
      '2 <\n<',
    ];
    for (const text of typed) expect(withoutAttachmentNote(text)).toBe(text);
    // Cut or not, only a start of the note goes.
    expect(withoutAttachmentNote('a line\n<b>bold', true)).toBe('a line\n<b>bold');
  });
});

describe('splitAttachedFiles', () => {
  const folder = (digit: string) => `/home/leah/.cache/cm/attachments/${digit.repeat(32)}`;
  const report = { path: `${folder('a')}/report_1.pdf`, name: 'report_1.pdf' };
  const sheet = { path: `${folder('b')}/销量表.xlsx`, name: '销量表.xlsx' };

  it('takes the files that end a message out of its words', () => {
    const text = `read these\n- ${report.path}\n- ${sheet.path}`;
    expect(splitAttachedFiles(text)).toEqual({ words: 'read these', files: [report, sheet] });
    expect(splitAttachedFiles(`- ${report.path}\n`)).toEqual({ words: '', files: [report] });
  });

  it('draws a file listed twice once', () => {
    const text = `- ${report.path}\n- ${report.path}`;
    expect(splitAttachedFiles(text)).toEqual({ words: '', files: [report] });
  });

  it('leaves everything else in the words', () => {
    for (const text of [
      'just words',
      '- milk\n- eggs',
      `- ${report.path}\nthen say what it is`,
      `- ${report.path} is the one I mean`,
      '- /home/leah/.cache/cm/attachments/notes.txt',
      `see ${report.path}`,
    ]) {
      expect(splitAttachedFiles(text), text).toEqual({ words: text, files: [] });
    }
  });
});
