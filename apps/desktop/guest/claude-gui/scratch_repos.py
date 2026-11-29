"""Scratch git repositories for the tests of gitrepo.py, worktrees.py and files.py.

Loaded by those tests and never sent to Linux. Git runs here on folders made for one test, with a
made-up identity and no configuration but what the test gives it: nothing of this machine's is
read, and the repository the tests are run from is out of its reach.
"""

import os
import subprocess
import tempfile
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
PARTS = ("history.py", "subagents.py", "branch.py", "gitrepo.py", "worktrees.py", "files.py", "notes.py", "mcpsources.py", "bridge.py")
KEY = "11111111-2222-4333-8444-555555555555"


SOURCE = ""
for part in PARTS:
    with open(os.path.join(HERE, part), encoding="utf-8") as source:
        SOURCE += source.read() + "\n"
# The app sends these files as one program; its name keeps `main()` from starting here.
PROGRAM = {"__name__": "combined"}
exec(compile(SOURCE, "combined", "exec"), PROGRAM)  # noqa: S102
# Anything a test forgets to point at its scratch folder fails instead of touching this machine.
PROGRAM.update(
    BASE=os.path.join(os.devnull, "cm"),
    MARKETPLACE=os.path.join(os.devnull, "marketplace"),
    NOTES_HOME=os.devnull,
)


class ScratchCase(unittest.TestCase):
    """A test with a folder of its own, where git knows nothing of this machine."""

    def setUp(self):
        handle = tempfile.TemporaryDirectory()
        self.addCleanup(handle.cleanup)
        # Git answers with real paths, and a Mac's temporary folder is reached through a link.
        self.scratch = os.path.realpath(handle.name)
        home = os.path.join(self.scratch, "home")
        self.config = os.path.join(home, ".claude")
        os.makedirs(self.config)
        # A hook hands its own repository on in variables like GIT_DIR: none of them comes along.
        environment = {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}
        environment.update(
            HOME=home,
            XDG_CONFIG_HOME=os.path.join(home, ".config"),
            CLAUDE_CONFIG_DIR=self.config,
            GIT_CONFIG_NOSYSTEM="1",
            GIT_CONFIG_GLOBAL=os.devnull,
            # Git never looks for a repository above the scratch folder.
            GIT_CEILING_DIRECTORIES=self.scratch,
            GIT_AUTHOR_NAME="Scratch",
            GIT_AUTHOR_EMAIL="scratch@example.invalid",
            GIT_COMMITTER_NAME="Scratch",
            GIT_COMMITTER_EMAIL="scratch@example.invalid",
        )
        patcher = mock.patch.dict(os.environ, environment, clear=True)
        patcher.start()
        self.addCleanup(patcher.stop)

    def git(self, folder, *arguments):
        """The test's own git, for setting a scene and for looking at what became of it."""
        quiet = subprocess.DEVNULL
        run = subprocess.run(["git", "-C", folder, *arguments], stdin=quiet, capture_output=True, text=True)
        self.assertEqual(run.returncode, 0, run.stderr)
        return run.stdout.strip()

    def write(self, folder, name, text="text\n"):
        path = os.path.join(folder, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as file:
            file.write(text)
        return path

    def commit(self, folder, name="notes.txt", text="text\n"):
        self.write(folder, name, text)
        self.git(folder, "add", "--", name)
        self.git(folder, "commit", "--quiet", "-m", f"Add {name}")

    def repository(self, name="repo"):
        """A repository with one commit on `main`."""
        root = os.path.join(self.scratch, name)
        os.makedirs(root)
        self.git(root, "init", "--quiet", "--initial-branch=main")
        self.commit(root, "README.md")
        return root

    def worktree(self, root, name, branch=None):
        """A worktree as `claude --worktree <name>` makes one."""
        path = os.path.join(root, ".claude", "worktrees", name)
        self.git(root, "worktree", "add", "--quiet", "-b", branch or f"worktree-{name}", path)
        return path

    def session(self, folder, key=KEY, prompt="fix it", mtime=None):
        """A conversation the CLI saved for `folder`, as history.py finds one."""
        path = os.path.join(PROGRAM["project_folder"](folder), f"{key}.jsonl")
        record = '{"type":"user","uuid":"u1","parentUuid":null,"message":{"role":"user","content":"%s"}}\n'
        self.write(os.path.dirname(path), os.path.basename(path), record % prompt)
        if mtime:
            os.utime(path, (mtime, mtime))
        return path
