import { describe, expect, it } from 'vitest';
import { pastesWords } from './pastedWords';

const picture = (name = 'image.png') => new File(['x'], name, { type: 'image/png' });

/** A clipboard with these files, and these words if any. */
const clipboard = (files: File[], words = '') => ({
  files,
  getData: (type: string) => (type === 'text/plain' ? words : ''),
});

describe('pastesWords', () => {
  it('takes the words of a sheet or a document over the picture of them', () => {
    expect(pastesWords(clipboard([picture()], 'Q3\t1,200\nQ4\t1,350\n'))).toBe(true);
    expect(pastesWords(clipboard([picture('image.tiff')], '第一段文字'))).toBe(true);
  });

  it('takes a picture with no words, or with only its address', () => {
    expect(pastesWords(clipboard([picture()]))).toBe(false);
    expect(pastesWords(clipboard([picture()], ' \n'))).toBe(false);
    for (const address of [
      'https://example.com/a.png',
      'file:///tmp/a.png',
      '/tmp/screen shot.png',
      'C:\\shots\\a.png',
    ]) {
      expect(pastesWords(clipboard([picture()], address)), address).toBe(false);
    }
  });

  it('reads nothing into a mark nobody sees, alone or beside an address', () => {
    for (const unseen of ['\ufffc', '\u200b', '\ufeff', '\ufffc\n', ' \u2060 ']) {
      expect(pastesWords(clipboard([picture()], unseen)), JSON.stringify(unseen)).toBe(false);
    }
    expect(pastesWords(clipboard([picture()], '\ufffchttps://example.com/a.png'))).toBe(false);
    expect(pastesWords(clipboard([picture()], '/tmp/a.png\ufffc'))).toBe(false);
    expect(pastesWords(clipboard([picture()], '第一段\ufffc文字'))).toBe(true);
  });

  it('takes files copied from a folder, whose names may come as words', () => {
    expect(pastesWords(clipboard([picture('holiday.png')], 'holiday.png'))).toBe(false);
    const pdf = new File(['pdf'], 'report.pdf', { type: 'application/pdf' });
    expect(pastesWords(clipboard([picture(), pdf], 'image.png\nreport.pdf'))).toBe(false);
  });
});
