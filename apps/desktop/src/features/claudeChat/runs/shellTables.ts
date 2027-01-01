// What well-known programs do, read by `shellRisk.ts`. Names are in lower case, so PowerShell's
// `Remove-Item` and Linux's `rm` stand side by side.

export type ShellLook = 'read' | 'search' | 'git' | 'other';
/**
 * Why a command never shares a line: it deletes, it commits or publishes, it stops something or
 * asks somebody, or its words leave open whether it does any of that.
 */
export type ShellRisk = 'delete' | 'publish' | 'decides' | 'unsure';

/** They set the scene for what follows, and say nothing of it. */
export const SETUP = new Set([
  ...['cd', 'pushd', 'popd', 'export', 'unset', 'set', 'setopt', 'shopt', 'source', '.', 'umask'],
  ...['true', 'false', ':', 'for', 'done', 'fi', 'case', 'esac', '}', 'break', 'continue', 'exit'],
  ...['return', 'local', 'declare', 'typeset', 'readonly', 'shift', 'read', 'trap', 'wait', 'in'],
  ...['mkdir', 'touch', 'mktemp', 'foreach', 'select', 'function', 'ulimit', 'alias', 'let'],
  ...['set-location', 'new-variable', 'start-sleep', 'param'],
]);
/** They run a script as if its lines stood here. */
export const SOURCING = /^(?:source|\.)$/;
/** A script that only sets up the shell: `activate`, `.zshrc`, `$PROFILE`, `nvm.sh`. */
export const SETTINGS =
  /^(?:activate(?:\.\w+)?|\..+|(?:nvm|asdf|conda|sdkman-init)\.sh|os-release|(?:\$|.*[._-])?(?:env|profile|completion|path)(?:[._-]+[a-z\d]+)*)$/i;

export const READERS = new Set([
  ...['cat', 'head', 'tail', 'less', 'more', 'nl', 'bat', 'sed', 'gsed', 'awk', 'gawk', 'xxd'],
  ...['hexdump', 'tac', 'zcat', 'get-content', 'gc'],
]);
export const SEARCHERS = new Set([
  ...['grep', 'egrep', 'fgrep', 'zgrep', 'rg', 'ag', 'find', 'fd', 'ls', 'tree', 'mdfind'],
  ...['dir', 'gci', 'get-childitem', 'select-string', 'sls', 'findstr', 'where.exe'],
]);
export const LOOKERS = new Set([
  ...['wc', 'stat', 'file', 'du', 'df', 'pwd', 'which', 'whereis', 'type', 'command', 'echo'],
  ...['printf', 'date', 'uname', 'sort', 'uniq', 'cut', 'tr', 'jq', 'yq', 'diff', 'cmp', 'comm'],
  ...['shasum', 'sha1sum', 'sha256sum', 'md5', 'md5sum', 'cksum', 'basename', 'dirname'],
  ...['realpath', 'readlink', 'ps', 'pgrep', 'lsof', 'netstat', 'id', 'whoami', 'hostname'],
  ...['sw_vers', 'uptime', 'vm_stat', 'free', 'nproc', 'getconf', 'locale', 'test', '[', '[['],
  ...['column', 'od', 'strings', 'seq', 'printenv', 'sleep', 'expr', 'bc', 'rev', 'fold', 'paste'],
  ...['join', 'ping', 'dig', 'nslookup', 'host', 'tasklist', 'ver', 'where'],
  ...['test-path', 'get-item', 'get-itemproperty', 'get-process', 'get-service', 'get-date'],
  ...['get-location', 'resolve-path', 'split-path', 'join-path', 'measure-object', 'select-object'],
  ...['where-object', 'sort-object', 'group-object', 'format-table', 'format-list', 'out-string'],
  ...['write-output', 'write-host', 'get-command', 'get-filehash', 'compare-object', 'get-volume'],
  ...['convertfrom-json', 'convertto-json', 'get-ciminstance', 'get-psdrive', 'get-member'],
]);

export const DELETERS = new Set([
  ...['rm', 'rmdir', 'unlink', 'trash', 'shred', 'srm', 'truncate', 'dd', 'wipefs', 'del', 'erase'],
  ...['rd', 'ri', 'remove-item', 'remove-itemproperty', 'clear-content', 'clear-recyclebin'],
  ...['rimraf', 'del-cli', 'npkill', 'dropdb', 'dropuser', 'nix-collect-garbage'],
]);
export const STOPPERS = new Set([
  ...['kill', 'pkill', 'killall', 'taskkill', 'xkill', 'shutdown', 'reboot', 'halt', 'poweroff'],
  ...['stop-process', 'spps', 'stop-service', 'restart-service', 'stop-computer', 'kill-port'],
  ...['restart-computer', 'service', 'rc-service'],
]);
/**
 * They move or change files, this computer or something elsewhere, write to somebody, or hand the
 * work to another agent, and which only their words say: each is told by itself.
 */
export const CHANGERS = new Set([
  ...['mv', 'cp', 'ln', 'install', 'rsync', 'scp', 'sftp', 'ftp', 'tar', 'zip', 'unzip', 'gzip'],
  ...['gunzip', '7z', 'ditto', 'patch', 'chmod', 'chown', 'chgrp', 'xattr', 'defaults', 'plutil'],
  ...['hdiutil', 'diskutil', 'mount', 'umount', 'mkfs', 'crontab', 'at', 'osascript', 'security'],
  ...['networksetup', 'pfctl', 'iptables', 'ufw', 'passwd', 'useradd', 'usermod', 'visudo'],
  ...['copy', 'move', 'ren', 'copy-item', 'move-item', 'rename-item', 'new-item', 'set-item'],
  ...['set-content', 'add-content', 'out-file', 'set-itemproperty', 'start-process', 'start'],
  ...['reg', 'schtasks', 'icacls', 'eval', 'iex', 'invoke-expression', 'parallel', 'flock'],
  ...['foreach-object', '%', 'invoke-command', 'start-job'],
  ...['robocopy', 'xcopy', 'fuser', 'softwareupdate', 'pmset', 'dscacheutil', 'pacman', 'screen'],
  ...['su', 'runuser', 'chroot', 'unshare', 'nsenter', 'wsl', 'alembic'],
  ...['mail', 'mailx', 'sendmail', 'msmtp', 'mutt', 'swaks'],
  ...['claude', 'codex', 'agy', 'gemini', 'aider', 'opencode', 'cursor-agent'],
  ...['nc', 'ncat', 'netcat', 'socat', 'telnet', 'ssh-copy-id'],
  ...['aws', 'gcloud', 'az', 'gsutil', 's3cmd', 'rclone', 'fly', 'flyctl', 'vercel', 'netlify'],
  ...['wrangler', 'heroku', 'firebase', 'supabase', 'railway', 'doctl', 'hcloud', 'stripe'],
  ...['ansible', 'ansible-playbook', 'pulumi', 'terragrunt', 'cdk', 'sst', 'kamal', 'cap'],
  ...['nomad', 'consul', 'vault', 'eas', 'fastlane', 'pm2', 'supervisorctl', 'twine', 'glab'],
]);
export const DATABASES = new Set([
  ...['psql', 'mysql', 'mariadb', 'sqlite3', 'duckdb', 'clickhouse-client', 'mongosh', 'mongo'],
  'redis-cli',
]);
export const FETCHERS = new Set([
  ...['curl', 'wget', 'http', 'https', 'xh', 'iwr', 'irm', 'invoke-webrequest'],
  'invoke-restmethod',
]);
export const INTERPRETERS =
  /^(?:(?:python|pypy)[\d.]*|node|nodejs|tsx|ts-node|vite-node|ruby|perl|php|lua|rscript|julia)$/;

/** What a program does by its subcommand. */
export interface Subcommands {
  /** Words that only say what the next one is about: `gh pr`, `docker compose`. */
  groups?: RegExp;
  look?: RegExp;
  delete?: RegExp;
  publish?: RegExp;
  decides?: RegExp;
  unsure?: RegExp;
  /** What any other subcommand counts as; without it, one like any command. */
  rest?: ShellRisk;
  /** The ones like any command, where the rest are not. */
  run?: RegExp;
  /** What deletes or stops may stand after options nothing here knows: every word is looked at. */
  isAnywhere?: boolean;
}

const PACKAGES: Subcommands = {
  groups: /^(?:cache|store|config|pip|pm)$/,
  look: /^(?:ls|list|ll|view|info|show|search|outdated|why|freeze|deps|leaves|doctor|get)$/,
  delete:
    /^(?:rm|remove|uninstall|un|unlink|prune|purge|autoremove|cleanup|clean|untap|unpublish)$/,
  publish: /^(?:publish|push|yank|deprecate|dist-tag|version)$/,
  // Somebody is asked who they are.
  decides: /^(?:login|logout|adduser)$/,
  unsure: /^(?:owner|access|token|org|team|hook)$/,
};
const CONTAINERS: Subcommands = {
  groups:
    /^(?:compose|container|image|volume|network|system|context|builder|buildx|machine|secret)$/,
  look: /^(?:ps|logs|images|inspect|version|info|ls|list|top|stats|port|history|diff|config)$/,
  delete: /^(?:rm|rmi|prune|down|remove)$/,
  decides: /^(?:stop|kill|restart|pause|unpause|login|logout)$/,
  publish: /^push$/,
  isAnywhere: true,
};
const TERRAFORM: Subcommands = {
  groups: /^(?:state|workspace)$/,
  look: /^(?:plan|show|validate|output|version|graph|providers|list|pull)$/,
  run: /^(?:fmt|init)$/,
  delete: /^(?:destroy|rm|delete)$/,
  rest: 'unsure',
  isAnywhere: true,
};

export const SUBCOMMANDS: Readonly<Record<string, Subcommands>> = {
  ...Object.fromEntries(
    [
      ...['npm', 'pnpm', 'yarn', 'bun', 'pip', 'pip3', 'uv', 'poetry', 'conda', 'gem', 'composer'],
      ...['apt', 'apt-get', 'dnf', 'yum', 'snap', 'port', 'winget', 'choco', 'scoop'],
    ].map((name) => [name, PACKAGES]),
  ),
  brew: {
    ...PACKAGES,
    groups: /^services$/,
    decides: /^(?:stop|restart|kill)$/,
  },
  docker: CONTAINERS,
  podman: CONTAINERS,
  'docker-compose': CONTAINERS,
  'podman-compose': CONTAINERS,
  terraform: TERRAFORM,
  tofu: TERRAFORM,
  gh: {
    groups:
      /^(?:pr|issue|run|release|repo|workflow|gist|label|secret|variable|project|cache|ruleset|auth)$/,
    look: /^(?:view|list|status|checks|diff|watch|search|verify)$/,
    delete: /^(?:delete|remove)$/,
    decides: /^(?:cancel|login|logout)$/,
    publish:
      /^(?:create|merge|close|comment|review|edit|reopen|ready|upload|rerun|run|sync|fork|transfer|lock|unlock|pin|unpin|rename|archive|set)$/,
    rest: 'unsure',
  },
  kubectl: {
    groups: /^(?:rollout|config|auth)$/,
    look: /^(?:get|describe|logs|version|top|explain|diff|status|history|view|events|can-i|cluster-info|get-contexts|current-context|api-resources)$/,
    delete: /^(?:delete|drain)$/,
    decides: /^(?:restart|undo|pause|cordon|scale)$/,
    rest: 'unsure',
    isAnywhere: true,
  },
  helm: {
    look: /^(?:list|ls|status|get|history|show|search|template|lint|version)$/,
    delete: /^(?:uninstall|delete|rollback)$/,
    rest: 'unsure',
    isAnywhere: true,
  },
  systemctl: { look: /^(?:status|show|cat|list-.*|is-.*)$/, rest: 'decides' },
  launchctl: { look: /^(?:list|print|print-disabled|blame|version)$/, rest: 'decides' },
  tmux: {
    look: /^(?:ls|list-.*|capture-pane|capturep|display-message|display|has-session|show-.*)$/,
    decides: /^(?:kill|respawn)-/,
    rest: 'unsure',
    isAnywhere: true,
  },
  cargo: {
    look: /^(?:tree|metadata|search|info|locate-project|pkgid)$/,
    delete: /^(?:clean|remove|rm|uninstall)$/,
    decides: /^(?:login|logout)$/,
    publish: /^(?:publish|yank|owner)$/,
  },
  go: { look: /^(?:list|version|env|doc)$/, delete: /^clean$/ },
  rustup: {
    groups: /^(?:toolchain|target|component|override|self)$/,
    look: /^(?:show|list|which|check)$/,
    delete: /^(?:uninstall|remove|unset)$/,
  },
  dotnet: { look: /^(?:list|--info|--version)$/, delete: /^(?:clean|remove)$/ },
  flutter: { look: /^(?:doctor|devices)$/, delete: /^clean$/ },
  xcrun: {
    groups: /^simctl$/,
    look: /^list$/,
    delete: /^(?:delete|erase|uninstall)$/,
    decides: /^(?:shutdown|terminate)$/,
  },
  adb: {
    look: /^(?:devices|logcat|version|get-state)$/,
    // `-c` empties the device's own log.
    delete: /^(?:uninstall|logcat (?:.* )?(?:-c|--clear)(?: .*)?)$/,
    decides: /^(?:kill-server|reboot)$/,
  },
  vagrant: {
    groups: /^(?:box|snapshot|plugin)$/,
    look: /^(?:status|global-status|version|port|ssh-config|validate|list|outdated)$/,
    run: /^(?:up|init|add|save|install|update|provision|rsync|package)$/,
    delete: /^(?:destroy|remove|prune|uninstall|delete|restore|pop)$/,
    decides: /^(?:halt|suspend|resume|reload)$/,
    rest: 'unsure',
  },
  openssl: { unsure: /^s_(?:client|server)$/ },
  // They let others in from outside.
  ngrok: { look: /^(?:version|help|diagnose)$/, run: /^(?:config|update)$/, rest: 'publish' },
  cloudflared: {
    groups: /^(?:tunnel|access)$/,
    look: /^(?:list|info|version|help)$/,
    run: /^update$/,
    delete: /^(?:delete|cleanup)$/,
    decides: /^login$/,
    rest: 'publish',
  },
};

/** Every word they are given is one more thing to do. */
export const TARGETS = /^(?:g?make|just|task|rake|mage|gradlew?|mvn|turbo|nx)$/;
/** Test runs and checks: what they are given are names of tests and files, not things to do. */
export const CHECKS =
  /^(?:tests?|nextest|vitest|jest|mocha|ava|playwright|cypress|pytest|unittest|tox|nox|rspec|phpunit|tsc|vue-tsc|typecheck|type-check|types|eslint|lint|biome|oxlint|prettier|stylelint|clippy|check|mypy|pyright|ruff|flake8|black|shellcheck|fmt|format|vet|bench|doc|e2e)(?:[:_-].*)?$/;
/** They change the files they check: said with the command's name. */
export const FIXES = /^--?(?:write|fix|fix-dangerously|in-place|apply|unsafe)$/;

/** Words that may mean something is gone, or no longer runs, once the command is through. */
export const DESTROYS = new Set([
  ...['rm', 'rmi', 'rmdir', 'remove', 'delete', 'del', 'drop', 'truncate', 'purge', 'prune'],
  ...['wipe', 'erase', 'clean', 'cleanup', 'clear', 'destroy', 'uninstall', 'reset', 'revert'],
  ...['rollback', 'flush', 'discard', 'unlink', 'trash', 'overwrite', 'undo', 'expire', 'evict'],
  ...['kill', 'stop', 'shutdown', 'terminate', 'quit', 'cancel', 'restart', 'abort'],
  ...['downgrade', 'teardown', 'nuke', 'deintegrate', 'unpublish', 'rimraf', 'npkill', 'dropdb'],
]);
/** Words that, in a command's name or in what it is told to do, may mean it goes out to others. */
export const SENDS = new Set([
  ...['publish', 'deploy', 'release', 'push', 'upload', 'submit', 'ship', 'promote', 'migrate'],
  ...['migration', 'migrations', 'send', 'notify', 'commit', 'merge', 'restore', 'import'],
]);
/** The same said as an option: `--release` and `--import` are not, they only say how. */
export const SENDING = /^--?(?:publish|deploy|push|upload|submit|send|promote|migrate)(?:$|[-=])/;
