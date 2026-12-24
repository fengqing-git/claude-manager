import { describe, expect, it } from 'vitest';
import { shellRead } from './shellRead';

const NAMES = Array.from({ length: 10_000 }, (_, at) => `A${at}`);

describe('shellRead', () => {
  it.each([
    ['git log --oneline -5', 'git'],
    ['cd /w/app && git status --short', 'git'],
    ['git branch --show-current', 'git'],
    ["sed -n '1,40p' src/a.ts", 'read'],
    ['cat a.ts | head -20', 'read'],
    ['grep -rn token src 2>/dev/null | sort', 'search'],
    ['find . -name "*.ts" 2>&1', 'search'],
    ['wc -l a.ts; ls', 'other'],
    ['git -C /w/app --no-pager log -3', 'git'],
    ['git tag --list "v*"', 'git'],
    ['gh pr view 12 --json state', 'other'],
    ['for f in a b; do cat $f; done', 'read'],
    ['if [ -f a.ts ]; then head -5 a.ts; fi', 'other'],
    ['# what is there\nls -la\\\n  src', 'search'],
    ["bash -lc 'cd /w && git status'", 'git'],
    ['docker compose -f a.yml ps', 'other'],
    ['systemctl --user status app', 'other'],
    ['kill -0 4242', 'other'],
    ['Get-ChildItem C:\\w -Recurse', 'search'],
    ['find src -name "*.ts" -exec wc -l {} +', 'search'],
    ['echo "rm -rf is not run here"', 'other'],
    ['git log --grep="rm -rf"', 'git'],
    ['node --version && pnpm -v', 'other'],
    ["sed -n '/show w here/p' a.txt", 'read'],
    // A backslash before what a shell would take for its own, not a Windows folder's.
    ['grep -rn foo\\|bar src', 'search'],
    ['grep -n "a\\" b" a.ts', 'search'],
    ['grep -n 5\\" | head', 'search'],
    ['ls src\\\n  -la', 'search'],
    ['cat my\\ file.ts', 'read'],
    ["awk -F\\| '{print $1}' a.txt", 'read'],
    ["cat a.csv | awk -F \\; '{print $1}'", 'read'],
    ['cut -d\\; -f1 a.csv | sort -t\\| -k2', 'other'],
    ['echo done\\; now more', 'other'],
    // Such a script sets up the shell for what follows.
    ['source .venv/bin/activate && ls', 'search'],
    ['source ~/.zshrc; git status', 'git'],
    ['. "$HOME/.cargo/env" && cargo --version', 'other'],
    ['source "$NVM_DIR/nvm.sh" && node -v', 'other'],
    ['set -a; source .env.local; set +a; cat a.ts', 'read'],
    ['. $PROFILE; Get-Content a.ts', 'read'],
    // A time to tell, not one to set.
    ['date -r 1700000000 +%F', 'other'],
    ['date -d 2026-01-01 +%s', 'other'],
    ['date -j -f %Y%m%d 20260101 +%s', 'other'],
    ['hostname -s', 'other'],
    ['git grep -n --or token', 'git'],
    ["sed -e 's/one/three/g' -e '/new width/d' a.txt", 'read'],
    ["sed -n '/^export/,/^}/p; $!d' a.ts", 'read'],
    [`sed -n "\${start},\${end}p" a.ts`, 'read'],
    ['sed -n "$start,$end p" a.ts', 'read'],
    ['nc -zv example.com 443', 'other'],
    ['docker-compose -f a.yml ps', 'other'],
    ['adb logcat -d', 'other'],
    ['vagrant status', 'other'],
    ['git branch -a --contains abc', 'git'],
    ["git branch --no-color -r --list 'x*'", 'git'],
    ['git tag --sort=-creatordate | head -5', 'git'],
    ['git merge-tree --write-tree main topic', 'git'],
  ])('takes %s for a look', (command, look) => {
    expect(shellRead(command)).toMatchObject({ look, risk: null });
  });

  it.each([
    'git diff > /tmp/a.patch',
    "sed -i '' 's/a/b/' a.ts",
    'find . -name "*.log" -exec chmod 600 {} ;',
    'cat a.ts | tee b.ts',
    'curl https://example.com',
    'echo hi > a.txt',
    'grep -q x a.ts && pnpm build',
    "sed -n '1,5w b.txt' a.txt",
    "awk -i inplace '{print $1}' a.txt",
    'uniq a.txt b.txt',
    'fd -Hx chmod 600',
    'go env -w GOFLAGS=-mod=mod',
    "yq -Pi '.a = 1' a.yml",
    // Elsewhere, and not here: it is told by the place.
    'ssh me@example.com uptime',
    'docker exec app cat /srv/a.conf',
    'kubectl exec pod -- ls /srv',
  ])('does not take %s for one: it may change something', (command) => {
    expect(shellRead(command).look).toBeNull();
  });

  it.each([
    ['rm -rf dist', 'delete'],
    ['cd app && rm -rf dist && pnpm build', 'delete'],
    ['ls *.tmp | xargs -n 1 rm', 'delete'],
    ['find . -name "*.tmp" -delete', 'delete'],
    ['git reset --hard HEAD~1', 'delete'],
    ['git checkout -- src/a.ts', 'delete'],
    ['git branch -D old', 'delete'],
    ['for f in *.tmp; do rm "$f"; done', 'delete'],
    ['if [ -d dist ]; then rm -rf dist; fi', 'delete'],
    ['find . -name "*.tmp" -exec rm {} \\;', 'delete'],
    ['ls *.tmp | xargs -I {} rm {}', 'delete'],
    ["bash -lc 'cd /w && rm -rf dist'", 'delete'],
    ["ssh -p 22 deploy@example.com 'rm -rf /srv/old'", 'delete'],
    ['ssh -T -q me@example.com rm -rf /srv/old', 'delete'],
    ['ssh -NTL 1:localhost:1 me@example.com -p 22 "rm -rf /srv/old"', 'delete'],
    ['sshpass -p a ssh me@example.com rm -rf /srv/old', 'delete'],
    ['docker compose -f a.yml exec -T app rm -rf /srv/old', 'delete'],
    ['git -C /w/app clean -fd', 'delete'],
    ["cat > a.py <<'E'\nprint(1)\nE\nrm b.py", 'delete'],
    ['git add -A && git commit -m x && rm -rf dist', 'delete'],
    ['git commit -m "fix: rm the old one"', 'publish'],
    ['git push origin main', 'publish'],
    ['gh pr create --fill', 'publish'],
    ['out=$(rm -rf dist)', 'delete'],
    ['echo `rm b.ts`', 'delete'],
    ['(cd app; rm b.ts)', 'delete'],
    ['sudo -u me rm b.ts', 'delete'],
    ['Remove-Item -Recurse C:\\w\\dist', 'delete'],
    ['docker compose -f a.yml down -v', 'delete'],
    ['docker exec -it app rm -rf /tmp/a', 'delete'],
    ['psql -c "delete from users"', 'delete'],
    ['gh api repos/a/b -X DELETE', 'delete'],
    ["bash -s <<'E'\nrm -rf dist\nE", 'delete'],
    ["cat > a.sh <<'E'\nrm -rf dist\nE\nbash a.sh", 'delete'],
    ['git push --force origin :old', 'delete'],
    ['npx rimraf dist', 'delete'],
    [': > a.log; pnpm build', 'delete'],
    ['> a.log', 'delete'],
    ['case "$x" in a) rm b.ts;; esac', 'delete'],
    ['wipe() { rm b.ts; }; wipe', 'delete'],
    // A line that goes on in the next one, indented as people write it.
    ['ls dist && \\\n  rm -rf dist', 'delete'],
    ['ls | \\\r\n  xargs rm', 'delete'],
    ['Get-ChildItem a | `\n  Remove-Item', 'delete'],
    ['git status && \\\n  git push', 'publish'],
    ['git add -A && \\\n  git commit -m x && \\\n  git push', 'publish'],
    ['cat <<\\E > a.md\ntext\nE\nrm b.ts', 'delete'],
    ['files=(a $(rm b.ts))', 'delete'],
    [`echo "\${A:-$(rm b.ts)}" $(( $(rm c.ts) + 1 ))`, 'delete'],
    ['((ls; rm b.ts) | cat)', 'delete'],
    // A Windows path may end in a backslash.
    ['Get-ChildItem C:\\work\\; Remove-Item -Recurse C:\\work\\dist', 'delete'],
    ['dir C:\\work\\| Remove-Item', 'delete'],
    ['dir .\\src\\\r\nRemove-Item .\\src\\old', 'delete'],
    ['Get-ChildItem .\\src\\; git push', 'publish'],
    ['dir "C:\\a b\\"; del "C:\\b\\"', 'delete'],
    ['if (Test-Path .\\dist\\) { Remove-Item .\\dist -Recurse }', 'delete'],
    ['cd C:\\; git push', 'publish'],
    ['cd \\; git push', 'publish'],
    ['cd \\\nRemove-Item a.txt', 'delete'],
    // The same for a folder's name alone, with no other backslash in it.
    ['dir src\\; Remove-Item -Recurse dist', 'delete'],
    ['ls ..\\; del x', 'delete'],
    ['dir src\\;del x', 'delete'],
    ['dir src\\| Remove-Item', 'delete'],
    ['dir src\\&& del x', 'delete'],
    ['dir "my files\\"; del x', 'delete'],
    ['dir "src\\" ; del "old\\"', 'delete'],
    ['dir src\\\r\nRemove-Item src\\old', 'delete'],
    ['dir $env:TEMP\\; git push', 'publish'],
    // What a script written on the line does when it is run in this very shell.
    ["cat > a.sh <<'E'\nrm -rf dist\nE\nsource a.sh", 'delete'],
    ["cat > a.sh <<'E'\ngit push\nE\n. ./a.sh && ls", 'publish'],
    ['npx rimraf@5 dist', 'delete'],
    ["docker run --rm app sh -c 'ls && rm -rf /w/dist'", 'delete'],
    ["find . -name '*.log' -exec sh -c 'rm \"$1\"' _ {} \\;", 'delete'],
    ['find . -type f -exec ls {} + -exec rm {} +', 'delete'],
    ['npm publish', 'publish'],
    ['pkill -f vite', 'decides'],
    ['systemctl --user stop app', 'decides'],
    ['launchctl kickstart -k gui/501/app', 'decides'],
    ['docker compose stop', 'decides'],
    ['tmux ls \\; kill-server', 'decides'],
    // The older name of `docker compose`, and what else goes by a name of its own.
    ['docker-compose -f a.yml down -v', 'delete'],
    ['docker-compose exec -T web rm -rf /srv/a', 'delete'],
    ['docker-compose stop', 'decides'],
    ['git fetch --prune', 'delete'],
    ['git fetch -p origin', 'delete'],
    ['adb logcat -c', 'delete'],
    ['adb -s emulator-5554 logcat --clear', 'delete'],
    ['vagrant destroy -f', 'delete'],
    ['vagrant halt', 'decides'],
    ["bash -c -- 'rm x'", 'delete'],
    ["bash -o pipefail -ceu 'rm x'", 'delete'],
    ["bash -s -- web <<'E'\nrm x\nE", 'delete'],
    ['cmd /c rd /s /q dist', 'delete'],
    ['powershell -NoProfile -Command cd app; Remove-Item x', 'delete'],
    ["cat > a <<'E'\n#!/bin/sh\nrm -rf dist\nE\nchmod +x a && ./a", 'delete'],
    // Somebody is asked who they are.
    ['docker login -u me registry.example.com', 'decides'],
    ['npm login', 'decides'],
    ['gh auth logout', 'decides'],
    // Others get in from outside.
    ['ngrok http 3000', 'publish'],
    ['cloudflared tunnel --url http://127.0.0.1:3000', 'publish'],
    ['git tag -a v1 -m "list --contains"', 'publish'],
    ['git branch --list -D old', 'delete'],
  ])('sees what %s does: %s', (command, risk) => {
    expect(shellRead(command).risk).toBe(risk);
  });

  it.each([
    'if ls; then @; fi',
    'if [[ $a == *.ts || -n "$b" ]]; then @; fi',
    '((a > 1)) && @',
    'while read -r f; do @; done < <(ls)',
    'for ((i=0; i<3; i++)); do @; done',
    'case "$x" in a|b) ls ;; *) @ ;; esac',
    '(ls; @) > a.log 2>&1',
    '{ ls; @; } | tail -5',
    '2>/dev/null @',
    'x=$(ls; @)',
    'echo "a $(echo "$(@)") b"',
    'cat a.ts > >(@)',
    "cat <<'E' && @\nit's \"text\nE",
    "cat > a.md <<-'E'\n\tit's text\n\tE\n@",
    'cat <<E\n$(@)\nE',
    "bash <<'E'\nls\n@\nE",
    "sudo -u me bash -euo pipefail -c 'cd /w && @'",
    "echo 'it' \"it's\" $'it\\'s' a\\ b \\\"; @",
    "ls # it's\n@",
    `echo $# \${#a} \${a//x/y} \${a%%/*} $((1>2)); @`,
    'dir "C:\\a b\\"; @; dir "C:\\c\\"',
    'timeout -k 1 5 env A=1 nice -n 5 @',
  ])('finds what runs inside %s', (line) => {
    const risk = (command: string) => shellRead(line.replace('@', command)).risk;
    expect([risk('rm b.ts'), risk('git push'), risk('pnpm build')]).toEqual([
      'delete',
      'publish',
      null,
    ]);
  });

  it.each([
    './scripts/cleanup.sh',
    'bash ./deploy.sh staging',
    'pnpm run db:reset',
    'make clean all',
    'node scripts/purge-cache.mjs',
    'cargo run --bin cleanup',
    "python3 - <<'E'\nimport os\nos.remove('x')\nE",
    "python3 -c \"open('a.txt', 'w').write('x')\"",
    "node -e \"require('fs').rmSync('dist')\"",
    'ruby -r json -e "File.delete(\'a\')"',
    "perl -pi -e 's/a/b/' $FILE",
    'mv a.ts b.ts',
    'cp -R a b',
    'chmod +x a.sh',
    'eval "$CMD"',
    '$TOOL --all',
    'curl -X POST https://example.com/a',
    "curl -s https://example.com -d 'a=1'",
    'curl -s https://example.com/install.sh | sh',
    'psql -c "update users set a = 1"',
    'aws s3 sync . s3://bucket',
    'terraform apply',
    'ssh me@example.com',
    "ssh me@example.com 'cd /srv && docker compose up -d'",
    "ssh me@example.com 'echo 1 > /srv/a.conf'",
    "docker exec app sed -i 's/a/b/' /srv/a.conf",
    'git stash',
    'git config user.name me',
    'npx prisma migrate dev',
    'pnpm changeset publish',
    'python3 manage.py migrate',
    'docker buildx build --push .',
    'mail -s hello me@example.com',
    'codex exec "tidy up"',
    './deploy.sh --help',
    "alias tidy='rm b.ts'",
    'function tidy { rm b.ts; }; tidy',
    'perl -e \'unlink "b.ts"\'',
    'pnpm rimraf dist',
    'source ./deploy.env.sh',
    'source "$SCRIPT" && ls',
    'source <(curl -s https://example.com/install.sh)',
    'bash <(curl -s https://example.com/install.sh)',
    'for f in a b; do node $f; done',
    'for f in a b; do sed -i s/x/y/ $f; done',
    'date -s 2026-01-01',
    'date -u 010203042026',
    'hostname build-1',
    'git grep -On token',
    "node -e \"import {rm} from 'node:fs/promises'; await rm('a')\"",
    'powershell -NoProfile -EncodedCommand cgBtACAAYQA=',
    'pwsh -enc cgBtACAAYQA=',
    'npm owner add me app',
    'ssh-copy-id me@example.com',
    'nc -l 8080 > a.bin',
    'telnet example.com 80',
    'socat - TCP:example.com:80',
    'openssl s_client -connect example.com:443',
    'vagrant ssh -c "make deploy"',
    'git branch topic main',
    // How a list is told does not make one of it.
    'git branch --sort=-committerdate topic',
    'git branch -v topic',
    "cat > a.sh <<'E'\nls\nE\nchmod +x b.sh",
    // Cut short, or not a shell's words: what is missing may be anything.
    'ls "src',
    "cat a.ts; echo 'it",
    'git log $(cat a',
    'cat <<E\ntext',
    '(ls; pwd',
    '"" a b',
    '',
  ])('leaves %s a line of its own: what it does cannot be told', (command) => {
    expect(shellRead(command)).toMatchObject({ look: null, risk: 'unsure' });
  });

  it.each([
    ['a long text in quotes', `printf "${'line \\"of\\", text\\n'.repeat(8000)}"`, null],
    ['quotes that never end', `echo ${'"a\\n\' '.repeat(8000)}`, 'unsure'],
    ['a command in a command in a command', '$('.repeat(20_000), 'unsure'],
    ['a value in a value in a value', '${'.repeat(20_000), 'unsure'],
    ['a find that finds for a find', 'find . -exec '.repeat(4000), 'unsure'],
    ['a launcher of launchers', 'npx '.repeat(20_000), 'unsure'],
    ['a computer behind a computer', 'ssh a '.repeat(8000), 'unsure'],
    ['thousands of small commands', `ls a\n${'echo a > b\n'.repeat(15_000)}`, null],
    ['a name of many parts', `source ./env${'_a'.repeat(60)}+.sh && ls`, null],
    ['a name of no end', `source ./${'env_'.repeat(50_000)}+ && ls`, null],
    ['ends taken far behind', `fd ${'a '.repeat(40_000)}-x b ${'\\; '.repeat(40_000)}`, 'unsure'],
    ['files opened over and over', `python3 -c "${'open(a '.repeat(30_000)}"`, null],
    ['lines printed over and over', `awk '{${'print a '.repeat(30_000)}}' a.txt`, 'unsure'],
    ['one swap that never ends', `sed '${'s|a'.repeat(30_000)}' a.txt`, 'unsure'],
    ['loops in loops', `${'for a in x y; do '.repeat(8000)}cat $a${'; done'.repeat(8000)}`, null],
    [
      'a file named by thousands of names',
      `${NAMES.map((name) => `${name}=a;`).join('')}cat $${NAMES.join('$')}`,
      null,
    ],
  ])('is through %s in no time, whatever it makes of it', (_, command, risk) => {
    const from = performance.now();
    expect(shellRead(command).risk).toBe(risk);
    expect(performance.now() - from).toBeLessThan(2000);
  });

  it('tells a command that only changes files by the files', () => {
    expect(shellRead("sed -i '' 's/a/b/' src/a.ts src/b.ts")).toMatchObject({
      edits: ['src/a.ts', 'src/b.ts'],
      risk: null,
    });
    expect(shellRead("cat > a.md <<'E'\nrm -rf is only written here\nE")).toMatchObject({
      edits: ['a.md'],
      risk: null,
    });
    expect(shellRead('echo x | tee -a a.log b.log').edits).toEqual(['a.log', 'b.log']);
    expect(shellRead("mkdir -p src && echo '' > src/a.py")).toMatchObject({
      edits: ['src/a.py'],
      risk: null,
    });
    expect(shellRead('jq .a a.json | sponge a.json').edits).toEqual(['a.json']);
    for (const text of ['1i\\\nexport const a = 1;', '/x/a\\\n  width: 1px;', '1i export a']) {
      expect(shellRead(`sed -i '${text}' a.ts`)).toMatchObject({ edits: ['a.ts'], risk: null });
    }
    // With another command beside it, it is that command's line, which names the file.
    expect(shellRead("sed -i 's/a/b/' a.ts && pnpm lint")).toMatchObject({
      edits: [],
      name: 'sed a.ts && pnpm lint',
    });
  });

  it('takes the right to run a script it has just written for part of writing it', () => {
    const write = "cat > tools/a.sh <<'E'\nrm -rf dist\nE\nchmod +x ./tools/a.sh";
    expect(shellRead(write)).toMatchObject({ edits: ['tools/a.sh'], risk: null });
    expect(shellRead(`${write} && ./tools/a.sh web`)).toMatchObject({
      name: 'a.sh',
      rest: 'web',
      risk: 'delete',
      risky: 'rm -rf dist',
    });
  });

  it('says which part of a longer command deletes or publishes', () => {
    expect(shellRead('cd /w/app && pnpm build && rm -rf dist/old').risky).toBe('rm -rf dist/old');
    expect(shellRead('git add -A && git commit -m x && git push').risky).toBe(
      'git commit -m x · git push',
    );
    expect(shellRead('git commit -m "$(cat <<\'E\'\nfix: a\n\nmore\nE\n)"').risky).toBe(
      'git commit -m …',
    );
    expect(shellRead(': > a.log; pnpm build').risky).toBe(': > a.log');
    expect(shellRead('pnpm build').risky).toBe('');
  });

  it.each([
    ['pnpm vitest run src/a.test.ts', 'pnpm vitest', 'src/a.test.ts'],
    ['pnpm vitest run', 'pnpm vitest', ''],
    ['pnpm run build --watch', 'pnpm run build', '--watch'],
    ['FOO=1 timeout 60 cargo test -p app', 'cargo test', '-p app'],
    ['cd app && export A=1 && pnpm lint && pnpm typecheck', 'pnpm lint && pnpm typecheck', ''],
    ["python3 -I - <<'E'\nprint(1)\nE", 'python3', '-I'],
    ['python3 -I tools/check.py --all', 'python3 check.py', '--all'],
    ['npx prettier --write src', 'npx prettier --write', '--write src'],
    ['uv run pytest tests/a.py', 'uv run pytest', 'tests/a.py'],
    ['docker run --rm app pnpm test', 'docker run', '--rm app pnpm test'],
    ['cargo test remove_old', 'cargo test', 'remove_old'],
    ['curl -s https://example.com/a', 'curl example.com', '-s https://example.com/a'],
    ['curl -s localhost:3000/a', 'curl localhost:3000', '-s localhost:3000/a'],
    [
      'curl -so a https://me:pw@example.com?a=1',
      'curl example.com',
      '-so a https://me:pw@example.com?a=1',
    ],
    ['curl -s $BASE/a', 'curl', '-s $BASE/a'],
    ['source ./setup.sh && ls', 'source setup.sh', ''],
    ['. ./x.sh a; cat a.ts', 'source x.sh', 'a'],
    ['. .\\setup.ps1; Get-ChildItem', 'source setup.ps1', ''],
    ['. "$PSScriptRoot\\common.ps1"; Build-All', 'source common.ps1 && Build-All', ''],
    ['source tools/setup.sh && pnpm build', 'source setup.sh && pnpm build', ''],
    ['source .venv/bin/activate && pytest a.py', 'pytest', 'a.py'],
    ['pnpm install && pnpm build --no-clean', 'pnpm install && pnpm build', ''],
    ['git add -A', 'git add', '-A'],
    ['python3 -m pytest tests -q', 'python3 -m pytest', 'tests -q'],
    ['pnpm --filter web build', 'pnpm build', ''],
    ['cargo +nightly test -p app 2> err.log', 'cargo test', '-p app'],
    ['git -C /w/app fetch origin', 'git fetch', 'origin'],
    ['if (( $a > 3 )); then pnpm build; fi', 'pnpm build', ''],
    ["awk '$3 > 10 {print $1}' a.txt && pnpm build", 'pnpm build', ''],
    ['docker compose -f a.yml up -d', 'docker compose up', '-d'],
    ['docker-compose -f a.yml up -d', 'docker-compose up', '-d'],
    ['docker-compose exec web pnpm test', 'docker-compose exec web', 'pnpm test'],
    // Only what they are named says that they sign in or take down.
    ['node scripts/shot.mjs login', 'node shot.mjs', 'login'],
    ['make down', 'make down', ''],
    ['terraform fmt', 'terraform fmt', ''],
    ['vagrant up', 'vagrant up', ''],
    ['powershell -ExecutionPolicy Bypass -File tools/a.ps1 web', 'powershell a.ps1', 'web'],
    ['ssh -p 22 me@example.com "df -h | head"', 'ssh me@example.com', 'df -h | head'],
    ['docker compose -f a.yml exec -T web pnpm test', 'docker compose exec web', 'pnpm test'],
    ['docker exec -it -u root app pnpm test', 'docker exec app', 'pnpm test'],
    ['kubectl exec -n a pod -c web -- ls /srv', 'kubectl exec pod', 'ls /srv'],
    ['npx vite build --mode test', 'npx vite build', '--mode test'],
    ['npx playwright test a.spec.ts', 'npx playwright test', 'a.spec.ts'],
    ['npx eslint src', 'npx eslint', 'src'],
    ['./tools/check.sh web --fast', 'check.sh', 'web --fast'],
    ['cargo test 2>&1 | tee /tmp/a.txt | tail -5', 'cargo test', ''],
    ['cargo test | tee a.txt', 'cargo test && tee a.txt', ''],
    ['(cd a && pnpm build) > a.log 2>&1', 'pnpm build', ''],
    // Said of how it is built, not of where it goes.
    ['cargo run --release', 'cargo run', '--release'],
    ['xcodebuild -configuration Release build', 'xcodebuild', '-configuration Release build'],
  ])('names %s by what it runs', (command, name, rest) => {
    expect(shellRead(command)).toMatchObject({ name, rest, look: null, risk: null });
  });

  it.each([
    ['pnpm build > a.txt 2>&1; echo "exit $?" >> a.txt', 'pnpm build'],
    ['pnpm build | tee a.txt; date >> a.txt', 'pnpm build && tee a.txt'],
    ['L=out/a.log; ./check.sh web; echo "exit $?" >> $L', 'check.sh'],
    ['L=out/a.log; cargo test | tee $L', 'cargo test'],
    // Nobody else writes there, so that is something it does.
    ['pnpm build && echo done > a.txt', 'pnpm build && echo a.txt'],
    ['echo done > a.log', 'echo a.log'],
  ])('leaves a note beside what a command says out of its name: %s', (command, name) => {
    expect(shellRead(command).name).toBe(name);
  });

  it('reads the script an interpreter is handed beside the words it is given', () => {
    const script = (code: string) => shellRead(`python3 -I - "$B" 2 <<'E'\n${code}\nE`);
    expect(script('print(1)')).toMatchObject({ name: 'python3', risk: null });
    expect(script("import os\nos.remove('a')").risk).toBe('unsure');
  });
});
