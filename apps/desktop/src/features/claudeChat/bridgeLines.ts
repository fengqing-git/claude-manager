// The bridge's output as numbered lines. The daemon numbers a held bridge's lines from 1 as it
// keeps them, and the app counts the same way, so `seenSeq` and `after` name the same line.

export interface NumberedLine {
  seq: number;
  /** Null for a line too long to keep: it still has its number. */
  line: string | null;
}

export class NumberedLines {
  private readonly decoder = new TextDecoder();
  private partial = '';
  private isSkipping = false;

  /** `last` is the number of the line before the first one pushed. */
  constructor(
    public last = 0,
    private readonly limit = 2 * 1024 * 1024,
  ) {}

  push(bytes: Uint8Array): NumberedLine[] {
    const lines = `${this.partial}${this.decoder.decode(bytes, { stream: true })}`.split('\n');
    this.partial = lines.pop() ?? '';
    const complete: NumberedLine[] = [];
    for (const line of lines) {
      this.last += 1;
      const isKept = !this.isSkipping && line.length <= this.limit;
      this.isSkipping = false;
      complete.push({ seq: this.last, line: isKept ? line : null });
    }
    if (this.partial.length > this.limit) {
      this.partial = '';
      this.isSkipping = true;
    }
    return complete;
  }
}
