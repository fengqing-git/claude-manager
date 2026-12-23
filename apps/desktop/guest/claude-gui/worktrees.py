"""The worktrees the CLI keeps for the folder's repository, for the chat view's switch and list.

Sent after gitrepo.py, between branch.py and bridge.py, as one program; it uses gitrepo.py's git
and history.py's session helpers. Reading is all most of it does. The commands that change
something are narrow: only a worktree under <root>/.claude/worktrees/ that git itself lists is ever
removed, locked or unlocked; it is unlocked only of the lock the tab's own `claude` left behind or
of KEEP_REASON's, and locked only with KEEP_REASON, on a Windows shared folder, when it holds no
lock and is on the CLI's own branch for it. Only one fixed line is ever added to the repository's
own exclude file, and only the `.git` link of such a worktree is made relative (gitrepo.py's
`relink_worktree`). A removal first renames what the worktree holds into a folder of its own
beside it, <root>/.claude/worktrees/.cm-removing-*, which is deleted after git is done; only such
folders are ever deleted that way.
"""

import contextlib
import itertools
import os
import re
import stat
import subprocess
import threading
import time

# Git cut short leaves a worktree half deleted that it no longer lists: this only keeps a git
# that hangs from holding its lane for good.
REMOVAL_TIMEOUT_S = 15 * 60
# A slow shared folder deletes some 20 files a second, minutes for a big worktree, while a rename
# is quick: git gets the worktree with only its `.git` left, and what was moved aside is deleted
# after the answer, by a process of its own.
ASIDE_PREFIX = ".cm-removing-"
# What could not be put back after a removal that failed: no removal ever deletes it.
KEPT_PREFIX = ".cm-not-removed-"
# Set aside this long ago, a folder is one whose deleting the VM stopped before it was done.
ASIDE_STALE_S = 600
MAX_SET_ASIDE = 100000
MAX_STALE_ASIDE = 20
DIRECTORY = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
# Git on Windows cannot follow the Linux path git here keeps for a worktree on a Windows shared
# folder, so it takes the worktree for gone, and `git worktree prune` or `git gc` there would
# forget it. Git forgets no locked worktree: one nobody holds wears this lock.
WINDOWS_SHARES = "/mnt/cm-host/"
KEEP_REASON = "kept by Claude Manager so that git on Windows does not prune it"
# A worktree whose HEAD was written this recently may be one the CLI is still setting up.
KEEP_AFTER_S = 120
MAX_WORKTREES = 50
MAX_PROCESSES = 4096
MAX_NAMES_SCANNED = 2000
MAX_SESSIONS_TRIED = 20
DETAIL_BUDGET_S = 12
# A tab's `claude` is hung up just before its worktree is removed: the time it gets to go.
SETTLE_S = 0.7
RECHECK_S = 0.2
GONE_TIMEOUT_S = 10
# Each lane runs two at a time: what tells a tab where it is never waits behind git counting
# what worktrees hold on a slow shared folder, and a removal or a release waits behind neither.
MAX_WORKTREE_RUNS = 2
# A tab asks three things at once when it opens, so those past the two that run wait their turn.
MAX_WORKTREE_QUEUE = 8
QUEUE_TIMEOUT_S = 10
# Below the 30 seconds the app waits for an answer: past this git is cut short, so a slow folder
# answers with what could be read instead of with nothing.
COMMAND_BUDGET_S = 25
LANES = ("quick", "detail", "change")
IGNORE_LINE = b"/.claude/worktrees/\n"
COMMIT_ID = re.compile(r"[0-9a-f]{4,40}")
REMOTE_BRANCH = re.compile(r"(?:remotes/)?origin/(.+)")
MAX_STAT_BYTES = 4096
MAX_LOCK_BYTES = 4096
START_TICKS = re.compile(rb"[0-9]{1,20}")
# How `claude` ends the reason of the lock it puts on its worktree, or on a subagent's.
LOCK_OWNER = re.compile(r"\(pid ([1-9][0-9]{0,9}) start ([0-9]{1,20})\)\Z")

worktree_slots = {lane: threading.BoundedSemaphore(MAX_WORKTREE_RUNS) for lane in LANES}
worktree_queue = {lane: threading.BoundedSemaphore(MAX_WORKTREE_RUNS + MAX_WORKTREE_QUEUE) for lane in LANES}
# The threads that remove or release a worktree, those that are done among them.
worktree_changes = []


def repo_info(folder):
    """What the worktree switch needs to know of the tab's folder."""
    answer = {
        "type": "repo_info",
        "state": "not_repository",
        "root": None,
        "branch": None,
        "head": None,
        "defaultBranch": None,
        "isIgnored": None,
    }
    try:
        repository = find_repository(folder)
    except NoGit:
        return {**answer, "state": "no_git"}
    if repository is None:
        return answer
    has_commits = ask_git(folder, ["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]) is not None
    head = ask_git(folder, ["rev-parse", "--short", "HEAD"]) if has_commits else None
    remote = ask_git(folder, ["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"])
    default = REMOTE_BRANCH.fullmatch(remote or "")
    return {
        **answer,
        "state": "ready" if has_commits else "no_commits",
        "root": repository.root,
        "branch": as_branch(ask_git(folder, ["symbolic-ref", "--quiet", "--short", "HEAD"])),
        "head": head if head and COMMIT_ID.fullmatch(head) else None,
        "defaultBranch": as_branch(default.group(1)) if default else None,
        "isIgnored": is_ignored(repository.root),
    }


def working_directories(proc):
    """Where each process this user can ask about stands, but the bridge's own git: one look at /proc."""
    found = set()
    try:
        with os.scandir(proc) as entries:
            for entry in itertools.islice(entries, MAX_PROCESSES):
                if entry.name.isdigit() and int(entry.name) not in running_gits:
                    try:
                        found.add(os.readlink(os.path.join(proc, entry.name, "cwd")))
                    except OSError:
                        pass
    except OSError:
        pass
    return found


def is_occupied(path, standing):
    real = os.path.realpath(path)
    return any(folder == real or folder.startswith(real + "/") for folder in standing)


def head_time(path, common):
    """When a worktree's HEAD was last written, in ms: all that tells of one nobody talked in."""
    try:
        descriptor = os.open(os.path.join(path, ".git"), os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        try:
            is_file = stat.S_ISREG(os.fstat(descriptor).st_mode)
            pointer = GIT_POINTER.fullmatch(os.read(descriptor, 2 * MAX_PATH_CHARS)) if is_file else None
        finally:
            os.close(descriptor)
        if not pointer:
            return None
        git_dir = os.path.realpath(os.path.join(path, os.fsdecode(pointer.group(1))))
        # The worktree's own file names this folder, so it is believed only inside the repository.
        if os.path.dirname(git_dir) != os.path.realpath(os.path.join(common, "worktrees")):
            return None
        return int(os.lstat(os.path.join(git_dir, "HEAD")).st_mtime * 1000)
    except (OSError, ValueError):
        return None


def last_activity(path, common):
    """(the newest conversation a worktree holds, when it was last written); with none, when its
    HEAD was last written."""
    folder = project_folder(path)
    found = []
    try:
        with os.scandir(folder) as entries:
            for entry in itertools.islice(entries, MAX_NAMES_SCANNED):
                key = entry.name[:-6]
                is_session = entry.name.endswith(".jsonl") and SESSION_ID.fullmatch(key)
                if is_session and entry.is_file(follow_symlinks=False):
                    found.append((entry.stat(follow_symlinks=False).st_mtime, key))
    except OSError:
        pass
    for _, key in sorted(found, reverse=True)[:MAX_SESSIONS_TRIED]:
        try:
            summary = summarize(folder, key)
        except (OSError, ValueError):
            continue
        if summary:
            return key, summary["updatedAt"]
    return None, head_time(path, common)


def list_worktrees(folder, has_detail, proc="/proc", clock=time.monotonic):
    """The worktrees the CLI keeps for the folder's repository, as the list's rows."""
    repository = find_repository(folder)
    entries = listed_worktrees(repository.root)[1:] if repository else []
    own = os.path.realpath(repository.top) if repository else None
    standing = working_directories(proc)
    deadline = clock() + DETAIL_BUDGET_S
    rows, is_partial = [], False
    for entry in entries:
        path = entry.get("worktree")
        is_there = "bare" not in entry and "prunable" not in entry
        name = managed_name(repository.root, path) if is_there else None
        if name is None or os.path.realpath(path) == own:
            continue
        if len(rows) >= MAX_WORKTREES:
            is_partial = True
            break
        row = {
            "path": path,
            "name": name,
            "branch": entry_branch(entry),
            "changes": None,
            "ahead": None,
            "lastActiveAt": None,
            "session": None,
            "isBusy": is_occupied(path, standing),
            "isLocked": "locked" in entry and not is_kept(entry),
        }
        if clock() > deadline:
            is_partial = True
        else:
            relink_worktree(repository.root, path)
            if not row["isBusy"] and is_settled(path, repository.common):
                keep_locked(repository, path, name, entry)
            row["session"], row["lastActiveAt"] = last_activity(path, repository.common)
            if has_detail:
                row["changes"], row["ahead"] = work_state(path, row["branch"])
        rows.append(row)
    return {"type": "worktree_list", "isPartial": is_partial, "worktrees": rows}


def worktree_status(folder, path, has_detail):
    """The linked worktree a directory is in and, with `has_detail`, the work it holds. None for
    the folder's own checkout and for what is no linked worktree, one that is gone among them."""
    if not is_plain_path(path):
        raise ValueError("bad path")
    answer = {"type": "worktree_status", "path": path, "worktree": None}
    there = find_repository(path) if os.path.isdir(path) else None
    if there is None or there.git_dir == there.common:
        return answer
    here = find_repository(folder)
    if here is not None and here.top == there.top:
        return answer
    name = managed_name(here.root, there.top) if here is not None and here.root == there.root else None
    if name is not None:
        relink_worktree(here.root, there.top)
    branch = as_branch(ask_git(there.top, ["symbolic-ref", "--quiet", "--short", "HEAD"]))
    changes, ahead = work_state(there.top, branch) if has_detail else (None, None)
    insertions, deletions = changed_lines(there.top) if has_detail else (None, None)
    worktree = {
        "path": there.top,
        "name": name or os.path.basename(there.top),
        "branch": branch,
        "isManaged": name is not None,
        "changes": changes,
        "insertions": insertions,
        "deletions": deletions,
        "ahead": ahead,
    }
    return {**answer, "worktree": worktree}


def outlasts_wait(is_there):
    """Whether something is still there after it got a while to go."""
    time.sleep(SETTLE_S)
    deadline = time.monotonic() + GONE_TIMEOUT_S
    while True:
        is_left = is_there()
        if not is_left or time.monotonic() >= deadline:
            return is_left
        time.sleep(RECHECK_S)


def is_still_used(path, is_plugin_alive, proc, has_wait):
    """Whether something still stands in a worktree. With `has_wait` the tab's own `claude` counts
    too, and both get a while to go."""
    if not has_wait:
        return is_occupied(path, working_directories(proc))
    return outlasts_wait(lambda: is_plugin_alive() or is_occupied(path, working_directories(proc)))


def process_start(pid, proc="/proc"):
    """When a process started, in clock ticks after boot: field 22 of /proc/<pid>/stat. None when
    that cannot be read."""
    try:
        descriptor = os.open(os.path.join(proc, str(pid), "stat"), os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        try:
            text = os.read(descriptor, MAX_STAT_BYTES)
        finally:
            os.close(descriptor)
        # The name in parentheses may hold spaces and parentheses of its own; field 3 follows it.
        start = text[text.rindex(b")") + 1 :].split()[19]
        return int(start) if START_TICKS.fullmatch(start) else None
    except (OSError, ValueError, IndexError):
        return None


def is_held_by(reason, plugin):
    """Whether a lock's reason names the tab's own `claude`, (pid, start) as the bridge learned
    them. A lock another account's VM or the Mac put on the shared folder never does, and nothing
    does when the start could not be read."""
    owner = LOCK_OWNER.search(reason) if isinstance(reason, str) else None
    return owner is not None and (int(owner[1]), int(owner[2])) == plugin


def is_gone(plugin, is_plugin_alive, proc):
    """Whether the tab's own `claude` runs no more: its pid is free, or a later process has it."""
    now = process_start(plugin[0], proc)
    return not is_plugin_alive() if now is None else now != plugin[1]


def listed_entry(repository, path):
    """Git's entry for a working tree. Character for character: a folder git does not list is
    never touched."""
    for entry in listed_worktrees(repository.root)[1:]:
        if entry.get("worktree") == path and "prunable" not in entry and "bare" not in entry:
            return entry
    return None


def managed_worktree(folder, path):
    """(repository, name, git's entry) of one of the CLI's worktrees that the folder does not
    stand in; else why there is none to change: "refused", or "gone" for one git does not list."""
    repository = find_repository(folder)
    if repository is None or not is_plain_path(path):
        return "refused"
    if not path.startswith(os.path.join(repository.root, ".claude", "worktrees") + "/"):
        return "refused"
    entry = listed_entry(repository, path)
    if entry is None:
        return "gone"
    name = managed_name(repository.root, path)
    own = (os.path.realpath(repository.root), os.path.realpath(repository.top))
    if name is None or os.path.realpath(path) in own:
        return "refused"
    return repository, name, entry


def is_kept(entry):
    return entry.get("locked") == KEEP_REASON


def set_kept(repository, path, is_on):
    """Puts the keeping lock on a worktree, or takes it off. True when git did."""
    lock = ["lock", "--reason", KEEP_REASON] if is_on else ["unlock"]
    return run_git(repository.root, ["worktree", *lock, "--", path], is_detached=True)[0] == 0


def keep_locked(repository, path, name, entry):
    """Locks one of the CLI's worktrees on a Windows shared folder that holds no lock, so that git
    on Windows keeps it too. Only one on the CLI's own branch for it: a task's worktree, on a
    `cm/…` branch, is the collaboration's to remove. Any lock already on it stays as it is."""
    is_clis = entry_branch(entry) == "worktree-" + name
    if repository.root.startswith(WINDOWS_SHARES) and is_clis and "locked" not in entry:
        set_kept(repository, path, True)


def is_settled(path, common, clock=time.time):
    """Whether a worktree's HEAD was written long enough ago that the CLI is done setting it up."""
    written = head_time(path, common)
    return written is not None and written < (clock() - KEEP_AFTER_S) * 1000


def take_off_left_lock(repository, path, entry, plugin, is_plugin_alive, proc):
    """Unlocks a worktree whose lock the tab's own `claude` did not take off on its way out, which
    it never does when it is hung up. True when git did."""
    if not is_held_by(entry.get("locked"), plugin) or not is_gone(plugin, is_plugin_alive, proc):
        return False
    return run_git(repository.root, ["worktree", "unlock", "--", path], is_detached=True)[0] == 0


def removal_answer(reason, is_branch_deleted=False):
    """What a removal comes to: done, or why not."""
    is_done = reason in ("", "gone")
    return {"type": "worktree_removed", "ok": is_done, "reason": reason, "isBranchDeleted": is_branch_deleted}


def remove_worktree(folder, path, is_forced, has_wait, is_plugin_alive, plugin_process, proc="/proc"):
    """Removes one of the CLI's worktrees, and its branch when that is the CLI's own for it."""
    found = managed_worktree(folder, path)
    if isinstance(found, str):
        return removal_answer(found)
    repository, name, entry = found
    is_used = is_still_used(path, is_plugin_alive, proc, has_wait)
    if has_wait:
        # The tab's own `claude` may have removed or unlocked it on its way out, or left its lock.
        entry = listed_entry(repository, path)
        if entry is not None and take_off_left_lock(repository, path, entry, plugin_process(), is_plugin_alive, proc):
            entry = listed_entry(repository, path)
        if entry is None:
            return removal_answer("gone")
    was_kept = is_kept(entry)
    if "locked" in entry and not was_kept:
        return removal_answer("locked")
    if is_used:
        return removal_answer("busy")
    if was_kept and not set_kept(repository, path, False):
        return removal_answer("locked")
    removed = remove_unlocked(repository, name, entry, path, is_forced)
    if was_kept and not removed["ok"]:
        set_kept(repository, path, True)
    return removed


def remove_unlocked(repository, name, entry, path, is_forced):
    """Removes one of the CLI's worktrees that holds no lock and that nothing stands in."""
    branch = entry_branch(entry)
    # Git keeps a clean worktree's submodules unless forced: it is left to say so.
    has_submodules = os.path.lexists(os.path.join(path, ".gitmodules"))
    aside = None if not is_forced and has_submodules else set_aside(repository, path)
    # Looked at once its files are aside, a worktree takes no work in between unnoticed.
    if not is_forced and work_state(path, branch, aside) != (0, 0):
        if aside is not None:
            put_back(aside, path)
        return removal_answer("dirty")
    force = ["--force"] if is_forced or aside is not None else []
    code = run_git(repository.root, ["worktree", "remove", *force, "--", path], REMOVAL_TIMEOUT_S, True)[0]
    if code != 0:
        if aside is not None:
            put_back(aside, path)
        # Git refuses a worktree that is not clean: without force, work came since it was looked at.
        return removal_answer("failed" if force or code is None else "dirty")
    if aside is not None:
        clear_away([aside, *stale_asides(os.path.dirname(aside))])
    if branch != "worktree-" + name:
        return removal_answer("")
    return removal_answer("", run_git(repository.root, ["branch", "-D", "--", branch], is_detached=True)[0] == 0)


def move_entries(source, target, kept=()):
    """Renames what the folder `source` holds into the folder `target`, but the names in `kept`,
    never over anything already there: (how many moved, how many stayed)."""
    moved = stayed = 0
    with contextlib.ExitStack() as folders:
        here = os.open(source, DIRECTORY)
        folders.callback(os.close, here)
        there = os.open(target, DIRECTORY)
        folders.callback(os.close, there)
        for name in itertools.islice(os.listdir(here), MAX_SET_ASIDE):
            if name in kept:
                continue
            try:
                os.lstat(name, dir_fd=there)
                stayed += 1
                continue
            except FileNotFoundError:
                pass
            except OSError:
                stayed += 1
                continue
            try:
                os.rename(name, name, src_dir_fd=here, dst_dir_fd=there)
                moved += 1
            except OSError:
                stayed += 1
    return moved, stayed


def set_aside(repository, path):
    """Moves what one of the CLI's worktrees holds, but its `.git`, into a new folder beside it.
    The folder, or None when nothing moved; what would not move stays for git to delete."""
    aside = os.path.join(repository.root, ".claude", "worktrees", ASIDE_PREFIX + os.urandom(6).hex())
    try:
        os.mkdir(aside, 0o700)
    except OSError:
        return None
    try:
        moved = move_entries(path, aside, kept=(".git",))[0]
    except OSError:
        moved = 0
    if moved > 0:
        return aside
    with contextlib.suppress(OSError):
        os.rmdir(aside)
    return None


def put_back(aside, path):
    """Returns to a worktree what set_aside moved out of it. What cannot go back keeps its folder,
    renamed so that no removal clears it away."""
    try:
        stayed = move_entries(aside, path)[1]
    except OSError:
        stayed = 1
    with contextlib.suppress(OSError):
        if stayed == 0:
            os.rmdir(aside)
        else:
            folder, name = os.path.split(aside)
            os.rename(aside, os.path.join(folder, KEPT_PREFIX + name[len(ASIDE_PREFIX) :]))


def stale_asides(folder, clock=time.time):
    """Folders set aside by removals whose deleting stopped before it was done."""
    found = []
    with contextlib.suppress(OSError), os.scandir(folder) as entries:
        for entry in itertools.islice(entries, MAX_NAMES_SCANNED):
            is_aside = entry.name.startswith(ASIDE_PREFIX) and entry.is_dir(follow_symlinks=False)
            if is_aside and entry.stat(follow_symlinks=False).st_mtime < clock() - ASIDE_STALE_S:
                found.append(entry.path)
                if len(found) == MAX_STALE_ASIDE:
                    break
    return found


def clear_away(paths):
    """Deletes folders set aside, in a process of its own that outlives the bridge."""
    quiet = subprocess.DEVNULL
    try:
        process = subprocess.Popen(
            ["rm", "-rf", "--", *paths], stdin=quiet, stdout=quiet, stderr=quiet, start_new_session=True
        )
    except OSError:
        return
    threading.Thread(target=process.wait, daemon=True).start()


def release_worktree(folder, path, has_wait, is_plugin_alive, plugin_process, proc="/proc"):
    """Takes off the lock the tab's own `claude` left on one of the CLI's worktrees, once that
    `claude` is gone; any other lock stays. `ok` says no lock of the tab's is left on it."""
    found = managed_worktree(folder, path)
    if isinstance(found, str):
        return {"type": "worktree_released", "ok": found == "gone"}
    repository, name, entry = found
    if has_wait:
        outlasts_wait(is_plugin_alive)
        entry = listed_entry(repository, path)
    plugin = plugin_process()
    if entry is not None and take_off_left_lock(repository, path, entry, plugin, is_plugin_alive, proc):
        entry = listed_entry(repository, path)
    if entry is not None:
        keep_locked(repository, path, name, entry)
    return {"type": "worktree_released", "ok": entry is None or not is_held_by(entry.get("locked"), plugin)}


def leaves_lock(common, plugin):
    """Whether a lock on any of the repository's worktrees names the tab's own `claude`. Read from
    git's own files: git reads far more of each worktree to list them."""
    with contextlib.suppress(OSError), os.scandir(os.path.join(common, "worktrees")) as entries:
        for entry in itertools.islice(entries, MAX_NAMES_SCANNED):
            with contextlib.suppress(OSError), open(os.path.join(entry.path, "locked"), "rb") as file:
                if is_held_by(file.read(MAX_LOCK_BYTES).decode("utf-8", "replace").strip(), plugin):
                    return True
    return False


def release_left_worktrees(is_plugin_alive, plugin_process, proc="/proc"):
    """As the channel closes: takes off every lock the tab's own `claude` leaves on the CLI's
    worktrees, its subagents' among them, once it is gone. A conversation ended without its tab (from
    a phone, a notification, or for standing idle) has nobody else to ask for it. A removal or a
    release under way ends first."""
    with contextlib.suppress(Exception):
        for change in worktree_changes:
            change.join()
        folder, plugin = os.getcwd(), plugin_process()
        repository = find_repository(folder) if None not in plugin else None
        if repository is None or not leaves_lock(repository.common, plugin):
            return
        outlasts_wait(is_plugin_alive)
        for entry in listed_worktrees(repository.root)[1:]:
            if is_held_by(entry.get("locked"), plugin):
                release_worktree(folder, entry.get("worktree"), False, is_plugin_alive, plugin_process, proc)


def add_exclusion(repository):
    """Appends the CLI's worktree folder to the repository's own exclude file."""
    named = ask_git(repository.root, ["rev-parse", "--git-path", "info/exclude"])
    if not named:
        return False
    path = os.path.join(repository.root, named)
    if not os.path.realpath(path).startswith(os.path.realpath(repository.common) + "/"):
        return False
    try:
        os.makedirs(os.path.dirname(path), exist_ok=True)
        # Read as well, for the one byte that tells whether the last line has its end.
        flags = os.O_RDWR | os.O_APPEND | os.O_CREAT | os.O_NOFOLLOW | os.O_NONBLOCK
        descriptor = os.open(path, flags, 0o644)
    except OSError:
        return False
    try:
        info = os.fstat(descriptor)
        if not stat.S_ISREG(info.st_mode):
            return False
        is_cut = info.st_size > 0 and os.pread(descriptor, 1, info.st_size - 1) != b"\n"
        os.write(descriptor, (b"\n" if is_cut else b"") + IGNORE_LINE)
        return True
    except OSError:
        return False
    finally:
        os.close(descriptor)


def ignore_worktrees(folder):
    """Has git ignore the CLI's worktree folder, unless it already does."""
    repository = find_repository(folder)
    is_done = repository is not None and (is_ignored(repository.root) or add_exclusion(repository))
    return {"type": "worktree_ignored", "ok": bool(is_done)}


def holds_session(folder, key):
    try:
        return stat.S_ISREG(os.lstat(os.path.join(folder, f"{key}.jsonl")).st_mode)
    except OSError:
        return False


def session_folder(key):
    """Where a session's file is: with the folder's own sessions, else with those of one of its
    repository's worktrees, which the CLI keeps under the worktree's own path."""
    own = project_folder(os.getcwd())
    if not SESSION_ID.fullmatch(key) or holds_session(own, key):
        return own
    try:
        repository = find_repository(os.getcwd())
        if repository is None:
            return own
        prefix = os.path.basename(project_folder(os.path.join(repository.root, ".claude", "worktrees") + "/"))
        projects = os.path.dirname(own)
        with os.scandir(projects) as entries:
            for entry in itertools.islice(entries, MAX_NAMES_SCANNED):
                folder = os.path.join(projects, entry.name)
                is_worktree = entry.name.startswith(prefix) and entry.is_dir(follow_symlinks=False)
                if is_worktree and holds_session(folder, key):
                    return folder
    except (OSError, ValueError):
        pass
    return own


def lane_of(command):
    """Which lane a command runs in; the app's worktreeRequests.ts `laneOf` says the same."""
    kind = command.get("type")
    if kind in ("worktree_remove", "worktree_release"):
        return "change"
    is_counted = kind in ("list_worktrees", "worktree_status") and command.get("detail") is True
    return "detail" if is_counted else "quick"


def answer_worktree(emit, command, is_plugin_alive, plugin_process, lane):
    request = command["requestId"]
    try:
        if not worktree_slots[lane].acquire(timeout=QUEUE_TIMEOUT_S):
            raise TimeoutError("two are still running")
        try:
            kind, folder = command["type"], os.getcwd()
            # A removal or a release keeps its own limits: cut short, git could be left halfway.
            with bounded(None if lane == "change" else COMMAND_BUDGET_S):
                answer = run_worktree_command(kind, folder, command, is_plugin_alive, plugin_process)
        finally:
            worktree_slots[lane].release()
        emit({**answer, "requestId": request})
    except Exception:
        # Says nothing of paths or of what git printed: the app shows its own words.
        emit({"type": "worktree_failed", "requestId": request})
    finally:
        worktree_queue[lane].release()


def run_worktree_command(kind, folder, command, is_plugin_alive, plugin_process):
    if kind == "repo_info":
        return repo_info(folder)
    if kind == "list_worktrees":
        return list_worktrees(folder, command.get("detail") is True)
    if kind == "worktree_status":
        return worktree_status(folder, command.get("path"), command.get("detail") is True)
    if kind == "worktree_remove":
        is_forced, has_wait = command.get("force") is True, command.get("wait") is True
        return remove_worktree(folder, command.get("path"), is_forced, has_wait, is_plugin_alive, plugin_process)
    if kind == "worktree_release":
        has_wait = command.get("wait") is True
        return release_worktree(folder, command.get("path"), has_wait, is_plugin_alive, plugin_process)
    if kind == "worktree_ignore":
        return ignore_worktrees(folder)
    raise ValueError("not a worktree command")


def start_worktree(emit, command, is_plugin_alive, plugin_process):
    """Answers on its own thread, two at a time in each lane, so git never holds up what a person
    is doing. `plugin_process` gives (pid, start) of the tab's own `claude`, None for what is not
    known."""
    request = command.get("requestId")
    if not isinstance(request, str) or not REQUEST_ID.fullmatch(request):
        return
    lane = lane_of(command)
    if not worktree_queue[lane].acquire(blocking=False):
        emit({"type": "worktree_failed", "requestId": request})
        return
    # A removal or a release is seen through even when the channel closes, so git is not left halfway.
    arguments = (emit, command, is_plugin_alive, plugin_process, lane)
    thread = threading.Thread(target=answer_worktree, args=arguments, daemon=lane != "change")
    if lane == "change":
        worktree_changes.append(thread)
    thread.start()
