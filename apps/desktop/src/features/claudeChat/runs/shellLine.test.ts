import { describe, expect, it } from 'vitest';
import { shellRead } from './shellRead';

const line = (command: string) => shellRead(command).line;
const firstLine = (command: string) => command.split('\n')[0] ?? '';

describe('the line of a command', () => {
  it.each([
    ['cd /w/app && pnpm vitest run a.test.ts', 'pnpm vitest run a.test.ts'],
    ['export PATH="/opt/bin:$PATH"; cd /w/app && cargo test -p app', 'cargo test -p app'],
    ['PATH=/opt/bin:$PATH; cargo test', 'cargo test'],
    ['cd /w/app && rm -rf dist', 'rm -rf dist'],
    ['cd "a && b"; pnpm build', 'pnpm build'],
    ['cd app\npnpm build\npnpm test', 'pnpm build'],
    ['cd app && \\\n  pnpm build --filter web', 'pnpm build --filter web'],
    ['cd app # the web one\npnpm build', 'pnpm build'],
    ['cd app\n# pnpm test\npnpm build', 'pnpm build'],
    ['cd C:\\work; $env:PATH = "C:\\tools;$env:PATH"; pnpm build', 'pnpm build'],
    ['cd /d D:\\work && npm run build', 'npm run build'],
    ["cd /w && \\\n  python3 - <<'E'\nprint(1)\nE", "python3 - <<'E'"],
    ['cd /w && (pnpm lint; pnpm build) | tail', '(pnpm lint; pnpm build) | tail'],
    ['cd /w && for f in a b; do cat $f; done', 'for f in a b; do cat $f; done'],
    ['cd app && make || echo failed', 'make || echo failed'],
    ['cd app && DRY_RUN=1 npm publish', 'DRY_RUN=1 npm publish'],
    ['cd app; exit 0; make install', 'exit 0; make install'],
  ])('leaves out the folder %j goes to first, and where programs are', (command, words) => {
    expect(line(command)).toBe(words);
  });

  it.each([
    // What stands behind `||` was not done, or only because the folder was not there.
    'cd app || { echo no; exit 1; }\nmake',
    'cd app 2>/dev/null || git clone https://example.com/a.git app',
    'cd app || exit 1; make',
    'cd app || cd web; make',
    'cd app | make',
    'cd app & make',
    'source .venv/bin/activate || python3 -m venv .venv',
    'export A=1 || rm -rf x',
    'true || make install',
    'exit 0; make install',
    // What is set may change what a command does.
    'DRY_RUN=1 npm publish',
    'export DRY_RUN=1; ./deploy.sh',
    'export A=1 PATH=/opt/bin; make',
    'PATH= make build',
    'GIT_DIR=/tmp/x git push',
    'DATABASE_URL=postgres://localhost/test pnpm migrate',
    'set -n; ./deploy.sh',
    'set -euo pipefail; pnpm lint && pnpm build',
    'source .venv/bin/activate && pytest a.py',
    // Commands run inside these.
    'cd "$(git rev-parse --show-toplevel)" && pnpm build',
    'cd `mktemp -d` && git clone https://example.com/a.git',
    'OUT=$(pnpm build 2>&1); echo "$OUT" | tail -5',
    'R=$(gh pr create --fill); echo $R',
    // It begins with another word, or goes nowhere else.
    '# Build the web app\ncd web\npnpm build',
    '# git push origin main\npnpm build',
    '(cd /w && pnpm build) > a.log',
    'cd app',
    'cd app &&',
    'cd ..; cd app',
    'cd app && cd web || exit 1; make',
    'export PATH=/opt/bin:$PATH; cd app',
  ])('is the first line of %j as it stands', (command) => {
    expect(line(command)).toBe(firstLine(command));
  });
});

describe('what a command says it is for', () => {
  const about = (command: string) => shellRead(command).about;
  const script = '# Count the lines. Then stop.\nprint(1)';

  it.each([
    ["python3 - <<'E'", 'python3'],
    ["cd /w && python3 -I - <<'E'", 'python3 -I'],
    ["timeout 60 python3 - web 2>&1 <<'E' | tail -5", 'timeout 60 python3 - web 2>&1 | tail -5'],
    ['node <<"E" > a.txt', 'node > a.txt'],
    ['bash -s -- web <<-\\E', 'bash -s -- web'],
    ["python3 - <<'E' && pnpm build", 'python3 && pnpm build'],
  ])('is what the script handed over by %s says first', (start, by) => {
    expect(about(`${start}\n${script}\nE`)).toEqual({ words: 'Count the lines', by });
  });

  it.each([
    // The comment may be a command put out of use, or tell of another one.
    '# Count the lines\npnpm lint',
    'cd /w\n# Count the lines\npnpm lint',
    '# git push origin main\npnpm build',
    'pnpm build # Count the lines',
    // A file only written; `bash` and the like may do something else with it.
    `cat > a.py <<'E'\n${script}\nE`,
    `cat > a.py <<'E'\n${script}\nE\npython3 a.py`,
    `cat <<'E' | python3 -\n${script}\nE`,
    `ssh me@example.com bash <<'E'\n${script}\nE`,
    `python3 a.py <<'E'\n${script}\nE`,
    `python3 -c 'print(1)' <<'E'\n${script}\nE`,
    // Which script is whose, or whether it ran, does not show at once.
    `python3 - <<'E' && bash <<'F'\n${script}\nE\nls\nF`,
    `pnpm build || python3 - <<'E'\n${script}\nE`,
    "bash <<'E'\n# git push origin main\npnpm build\nE",
    "python3 - <<'E'\n# os.remove('a')\n# Count the lines\nprint(1)\nE",
    "python3 - <<'E'\nprint(1)\n# Too late\nE",
  ])('is not told of %j', (command) => {
    expect(about(command)).toBeNull();
  });
});

describe('a script that is written and run in one go', () => {
  const python = "import os\n# os.rmdir('b')\nos.remove('x')\nopen('a', 'w')";
  const shell = 'ls\nrm -rf dist\ngit push';
  const write = (file: string, text: string) => `cat > ${file} <<'E'\n${text}\nE\n`;

  it.each([
    [`${write('a.sh', shell)}bash a.sh`, 'delete', 'rm -rf dist · git push'],
    [`${write('/tmp/a.sh', shell)}bash -ex /tmp/a.sh web`, 'delete', 'rm -rf dist · git push'],
    [`${write('a.sh', shell)}chmod +x a.sh && ./a.sh`, 'delete', 'rm -rf dist · git push'],
    [`${write('./a.sh', shell)}. a.sh`, 'delete', 'rm -rf dist · git push'],
    [`${write('a.py', python)}python3 a.py`, 'unsure', "os.remove('x')"],
    [`${write('a.py', 'import subprocess\nsubprocess.run(x)')}python3 a.py`, 'unsure', 'cat'],
    [`python3 - <<'E'\n${python}\nE`, 'unsure', "os.remove('x')"],
    ["node -e \"const fs = require('fs'); fs.rmSync('dist')\"", 'unsure', "fs.rmSync('dist')"],
    ["python3 - <<'E'\nimport subprocess\nE", 'unsure', 'python3 -'],
  ])('is told by the statements in it that delete or publish: %j', (command, risk, risky) => {
    expect(shellRead(command)).toMatchObject({ risk, risky });
  });

  it.each([
    ['python3', 'say("shutil.rmtree(\'dist\')")'],
    ['python3', "text = '''\nshutil.rmtree('dist')\n'''"],
    ['python3', 'print(1)  # then os.remove("a")'],
    ['node', "const text = `\nfs.rmSync('dist')\n`;"],
    ['node', "/* Once it was\nfs.rmSync('dist')\n*/"],
    ['node', 'const text = "never closed; fs.rmSync(1)'],
  ])('is not told by what it only quotes or remarks: %s, %j', (program, code) => {
    const read = shellRead(`${program} - <<'E'\n${code}\nE`);
    expect(read).toMatchObject({ risk: 'unsure', risky: `${program} -` });
  });

  it.each([
    ['git add a.sh', 'unsure', 'cat'],
    ["git add a.sh && git commit -m 'add it'", 'publish', 'cat · git commit -m add it'],
    ['scp a.sh example.com:/x', 'unsure', 'cat · scp a.sh example.com:/x'],
    ['cp a.sh /tmp/', 'unsure', 'cat · cp a.sh /tmp/'],
    ['cat a.sh', 'unsure', 'cat'],
    ['ls -l a.sh', 'unsure', 'cat'],
    ['wc -l a.sh', 'unsure', 'cat'],
    ['git diff a.sh', 'unsure', 'cat'],
    ['shellcheck a.sh', 'unsure', 'cat'],
    ['pnpm prettier --write a.sh', 'unsure', 'cat'],
    // It is only read here, and another file is run there.
    ['bash -n a.sh', 'delete', 'cat'],
    ['bash tools/a.sh', 'delete', 'cat'],
    ['bash b.sh a.sh', 'delete', 'cat'],
  ])('is told by none of them where it is only named: %s', (later, risk, risky) => {
    expect(shellRead(`${write('a.sh', shell)}${later}`)).toMatchObject({
      risk,
      risky,
      about: null,
    });
  });

  it('is no script at all when it is a text about one', () => {
    const text = '# How to clean\n\nRun `rm -rf dist`, then `git push`.';
    for (const later of ['git add docs/a.md', 'pnpm prettier --write docs/a.md']) {
      const read = shellRead(`${write('docs/a.md', text)}${later}`);
      expect(read).toMatchObject({ risk: 'unsure', risky: 'cat', about: null });
    }
    const pr = shellRead(`${write('b.md', text)}gh pr create --body-file b.md`);
    expect(pr.risky).toBe('cat · gh pr create --body-file b.md');
  });
});
