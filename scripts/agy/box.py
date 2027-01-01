"""The box the official program runs in (bubblewrap): no network, a home folder that is thrown away
afterwards, and no sight of the real one."""

from pathlib import Path

HOME = "/home/lab"
AGY = "/opt/agy"
WORK = f"{HOME}/work"
# The program tells what the computer is called, and a recording keeps it.
NAME = "linux"


def words(package, home, *command, binds=(), env=None):
    """The command line that runs `command` in the box. `package` is a folder with `agy` in it, `home` a
    folder for the program to call home, and `binds` are more options of bubblewrap."""
    box = ["bwrap", "--unshare-all", "--hostname", NAME, "--die-with-parent", "--clearenv"]
    box += ["--ro-bind", "/usr", "/usr"]
    for name in ("bin", "lib", "lib64", "sbin"):
        if Path("/usr", name).exists():
            box += ["--symlink", f"usr/{name}", f"/{name}"]
    box += ["--overlay-src", "/etc", "--tmp-overlay", "/etc"]
    box += ["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--bind", str(home), HOME]
    box += ["--ro-bind", str(package), AGY, *binds]
    settings = {
        "HOME": HOME, "PATH": f"{AGY}:/usr/bin:/bin", "LANG": "C.UTF-8", "TERM": "dumb",
        # As our launcher has them.
        "AGY_CLI_DISABLE_AUTO_UPDATE": "true", "AGY_CLI_FORCE_FILE_TOKEN_STORAGE": "true",
        **(env or {}),
    }
    for name, value in settings.items():
        box += ["--setenv", name, value]
    return [*box, "--chdir", WORK, *command]
