import { describe, expect, it } from 'vitest';
import { shellRead } from './shellRead';

const files = (command: string) => shellRead(command).files;

describe('the files a command reads', () => {
  it.each([
    ["sed -n '1,40p' src/a.ts", ['src/a.ts']],
    ['head -n 5 a.ts b.ts', ['a.ts', 'b.ts']],
    ['for f in a b; do cat src/$f.ts; done', ['src/a.ts', 'src/b.ts']],
    ['for f in a.ts b.ts; do echo "== $f"; cat "$f" | head -20; done', ['a.ts', 'b.ts']],
    ['for f in *.ts; do sed -n 1,3p "$f"; done', ['*.ts']],
    ['for f in a.ts b.ts\ndo\n  cat $' + '{f}\ndone; cat $f', ['a.ts', 'b.ts', '$f']],
    ['for a in x y; do for b in 1 2; do cat $a/$b; done; done', ['x/1', 'x/2', 'y/1', 'y/2']],
    ['for f in a.ts b.ts; do cat $f; done; cat c.ts', ['a.ts', 'b.ts', 'c.ts']],
  ])('names those a loop goes through: %s', (command, names) => {
    expect(files(command)).toEqual(names);
  });

  it.each([
    // Set by what runs, by the reader's own shell, or more than once.
    ['cat $HOME/.zshrc', ['$HOME/.zshrc']],
    ['cat "$ROOT/src/a.ts" "$ROOT/src/b.ts"', ['$ROOT/src/a.ts', '$ROOT/src/b.ts']],
    ['D=$(git rev-parse --show-toplevel); cat $D/a.ts', ['$D/a.ts']],
    ['D=src; cat $D/a.ts', ['$D/a.ts']],
    ['cat src/routes/$id.tsx', ['src/routes/$id.tsx']],
    ['f=a.ts; cat $f; f=b.ts; cat $f', ['$f', '$f']],
    ['while read -r f; do cat "$f"; done < list.txt', ['$f']],
    ['for f in a.ts $(ls src); do cat $f; done', ['$f']],
    ['for f in a.ts "$B"; do cat $f; done', ['$f']],
    ['for f in a b; do f=$f.ts; cat $f; done', ['$f']],
    ['for i in 1 2; do ((i++)); cat a$i; done', ['a$i']],
    ['for f in a b; do cat $f; done; for f in c d; do cat $f; done', ['$f', '$f']],
    ['for f in a b; do cat $' + '{f%.ts}.js; done', ['$' + '{f%.ts}.js']],
    // Not surely read for each of them.
    ['for f in a b; do [ -f $f ] && cat $f; done', ['$f']],
    ['for f in a b; do if [ -f $f ]; then cat $f; fi; done', ['$f']],
    ['for f in a b; do cat $f && break; done', ['$f']],
    ['for f in a b; do cat $f; break; done', ['$f']],
    ['for f in a b; do for g in $(ls); do cat $f; done; done', ['$f']],
    ['for f in a b; do cat $f', ['$f']],
  ])('leaves every other name as it is written: %s', (command, names) => {
    expect(files(command)).toEqual(names);
  });
});
