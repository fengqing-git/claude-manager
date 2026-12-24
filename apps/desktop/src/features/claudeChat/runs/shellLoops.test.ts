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
    ['for f in a.ts b.ts\ndo\n  cat $' + '{f}\ndone; cat $f', ['a.ts', 'b.ts']],
    ['for a in x y; do for b in 1 2; do cat $a/$b; done; done', ['x/1', 'x/2', 'y/1', 'y/2']],
    ['for f in a.ts b.ts; do cat $f; done; cat c.ts', ['a.ts', 'b.ts', 'c.ts']],
    ['D=x; for f in a b; do cat $D/$f.ts; done', ['x/a.ts', 'x/b.ts']],
    ['D=src; cat $D/a.ts; F=b.ts; cat $F', ['src/a.ts', 'b.ts']],
    ["bash <<'E'\nfor f in a.ts b.ts; do cat $f; done\nE", ['a.ts', 'b.ts']],
  ])('names those the line itself tells: %s', (command, names) => {
    expect(files(command)).toEqual(names);
  });

  it.each([
    // One file each, in a folder that is one and the same; or a name that is no variable.
    ['cat $HOME/.zshrc', ['$HOME/.zshrc']],
    ['cat "$ROOT/src/a.ts" "$ROOT/src/b.ts"', ['$ROOT/src/a.ts', '$ROOT/src/b.ts']],
    ['D=$(git rev-parse --show-toplevel); cat $D/a.ts', ['$D/a.ts']],
    ['cat src/routes/$id.tsx', ['src/routes/$id.tsx']],
  ])('leaves other names as they are written: %s', (command, names) => {
    expect(shellRead(command)).toMatchObject({ look: 'read', files: names });
  });

  it.each([
    // Set by what runs, or more than once.
    ['f=a.ts; cat $f; f=b.ts; cat $f', []],
    ['F=$(ls | head -1); cat $F', []],
    ['cat a.ts; F=b.ts ls; cat $F', ['a.ts']],
    ['while read -r f; do cat "$f"; done < list.txt', []],
    ['for f in a.ts $(ls src); do cat $f; done', []],
    ['for f in a.ts "$B"; do cat $f; done', []],
    ['for f in a b; do f=$f.ts; cat $f; done', []],
    ['for i in 1 2; do ((i++)); cat a$i; done', ['a*']],
    ['for f in a b; do cat $f; done; for f in c d; do cat $f; done', []],
    ['for l in a b; do cat $l/x; done; for l in c d; do cat $l/x; done', ['*/x', '*/x']],
    ['for f in a b; do cat $' + '{f%.ts}.js; done', ['*.js']],
    // Not surely read for each of them.
    ['for f in a b; do [ -f $f ] && cat $f; done', []],
    ['for f in a b; do if [ -f $f ]; then cat $f; fi; done', []],
    ['for f in a b; do cat $f && break; done', []],
    ['for f in a b; do cat $f; break; done', []],
    ['for f in a b; do for g in $(ls); do cat $f; done; done', []],
    ['for f in a b; do cat $f', []],
    // How many files these are, only the folder knows.
    ['cat src/*.ts a.ts', ['src/*.ts', 'a.ts']],
    ['cat src/{a,b}.ts', ['src/{a,b}.ts']],
    ['cat $(git ls-files) a.ts', ['a.ts']],
    ['cat "$1" "$@"', []],
    ['cat < a.ts', []],
  ])('counts none where the line does not tell which they are: %s', (command, names) => {
    expect(shellRead(command)).toMatchObject({ look: 'other', files: names });
  });

  it.each([
    ['tail -n +40 a.ts', ['a.ts']],
    ["sed -n -e '1,5p' -e '9p' a.ts", ['a.ts']],
    ["awk -F , -v n=3 'NR==n {print $1}' a.csv", ['a.csv']],
    ['awk 1 a.csv b.csv', ['a.csv', 'b.csv']],
  ])('takes no script and no number for a file: %s', (command, names) => {
    expect(shellRead(command)).toMatchObject({ look: 'read', files: names });
  });
});
