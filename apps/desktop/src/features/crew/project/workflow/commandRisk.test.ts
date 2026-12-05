import { describe, expect, it } from 'vitest';
import { commandRisks, wordsOf } from './commandRisk';

const PROJECT = '/Users/me/Developer/app';
const SHARED = '/Users/me/Shared/tools';
const risks = (command: string) => commandRisks(command, [PROJECT, SHARED]);

describe('a command’s words', () => {
  it('takes quotes off, splits operators and keeps Windows paths', () => {
    expect(wordsOf(`a "b c" 'd'e && f;g`)).toEqual(['a', 'b c', 'de', '&', '&', 'f', ';', 'g']);
    expect(wordsOf('C:\\tools\\run.ps1 x\\ y')).toEqual(['C:\\tools\\run.ps1', 'x y']);
  });
});

describe('what members can change of a command', () => {
  it('names scripts in the project folder, where the command runs', () => {
    expect(risks('scripts/submit.sh')).toEqual([
      { kind: 'file', word: 'scripts/submit.sh', folder: PROJECT },
    ]);
    expect(risks('bash ./ci/submit --fast')).toEqual([
      { kind: 'file', word: './ci/submit', folder: PROJECT },
    ]);
    expect(risks('python3 tools/submit.py > /tmp/out.log')).toEqual([
      { kind: 'file', word: 'tools/submit.py', folder: PROJECT },
    ]);
  });

  it('follows ~, $HOME and the project’s variable into shared folders', () => {
    expect(risks('~/Shared/tools/submit')).toEqual([
      { kind: 'file', word: '~/Shared/tools/submit', folder: SHARED },
    ]);
    expect(risks('"$CM_PROJECT_DIR/bin/x"')).toEqual([
      { kind: 'file', word: '$CM_PROJECT_DIR/bin/x', folder: PROJECT },
    ]);
    expect(risks('sh -c "cd /tmp && $HOME/Shared/tools/go.sh"')).toEqual([
      { kind: 'file', word: '$HOME/Shared/tools/go.sh', folder: SHARED },
    ]);
  });

  it('says a build tool does what the project’s files say', () => {
    expect(risks('make submit')).toEqual([{ kind: 'runner', word: 'make submit' }]);
    expect(risks('env=1 npm run submit')).toEqual([{ kind: 'runner', word: 'npm run' }]);
    expect(risks('python3 -m ci.submit')).toEqual([{ kind: 'runner', word: 'python3 ci.submit' }]);
    expect(risks('bun run submit')).toEqual([{ kind: 'runner', word: 'bun run' }]);
  });

  it('warns about a task’s own worktree', () => {
    expect(risks('"$CM_WORKTREE/submit.sh"')).toEqual([
      { kind: 'worktree', word: '$CM_WORKTREE/submit.sh' },
    ]);
  });

  it('says git and gh run what the repository’s hooks and settings say', () => {
    expect(risks('gh pr create --title "$CM_TASK_TITLE"')).toEqual([{ kind: 'git', word: 'gh' }]);
    expect(risks('git push origin HEAD:refs/heads/queue')).toEqual([{ kind: 'git', word: 'git' }]);
    expect(risks('/usr/bin/git fetch && git push')).toEqual([{ kind: 'git', word: 'git' }]);
    expect(risks('bash -c "cd /tmp && GIT_TRACE=1 Git.exe push"')).toEqual([
      { kind: 'git', word: 'Git.exe' },
    ]);
    expect(risks('mergebot --at "$(git rev-parse HEAD)"')).toEqual([{ kind: 'git', word: 'git' }]);
    expect(risks('mergebot --pr `/opt/homebrew/bin/gh pr view`')).toEqual([
      { kind: 'git', word: 'gh' },
    ]);
    expect(risks('digit-tool run; /opt/legit submit')).toEqual([]);
  });

  it('leaves programs on PATH, outside files and branch names alone', () => {
    expect(risks('/usr/local/bin/mergebot submit')).toEqual([]);
    expect(risks('scripts/../../elsewhere/x.sh')).toEqual([]);
  });
});
