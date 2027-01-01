"""Every command agy runs goes through the app's shell file (BASH_ENV) into the group of commands with a limit, once, as
the same process of agy's; one that is ended there, for wanting too much memory, has failed for the model and the turn
goes on. In this box a stand-in plays `systemd-run`.

Relied on by crates/cm-instance/src/agy/agy-shell and agy-launcher."""
import os
import socket

from bed import ours, plugin
from bed.model import call, run, say, script
from bed.scene import HOME, OUT, WORK, Scene, read, write

s = Scene("capped")
plugin.install()
told = f"{OUT}/wrapped.txt"
write(f"{HOME}/bin/systemd-run", f"""#!/bin/sh
echo "$$ of $(cat /proc/$PPID/comm): $*" >> {told}
while [ "$1" != -- ]; do shift; done
shift
exec "$@"
""")
os.chmod(f"{HOME}/bin/systemd-run", 0o755)
runtime = "/tmp/run"
os.makedirs(f"{runtime}/systemd")
manager = socket.socket(socket.AF_UNIX)
manager.bind(f"{runtime}/systemd/private")

shell = f"{ours.LIBEXEC}/agy-shell"
managed = {"BASH_ENV": shell, "XDG_RUNTIME_DIR": runtime, "PATH": f"{HOME}/bin:{os.environ['PATH']}"}
a = s.app(env=managed)
talk, _ = s.open(a)
later = run(f"sleep 1; echo late > {WORK}/late.txt")
_, end = s.say(a, talk, script([run("echo $$ [$BASH_ENV]; bash -c 'echo inner'")], [run("kill -TERM $$")], [run("kill -KILL $$")],
                               [later], [say("end")]))
first, ended, killed, *_ = s.model.outputs()
wrapped = read(told).splitlines()
s.has("a command runs as it is", first, "inner", "[]")
s.has("in the group, as the process agy started", wrapped[0], "of agy: --user --scope", "--property=OOMPolicy=continue", "--slice=cm-commands.slice")
s.has("which is the one it still is", first, wrapped[0].split()[0] + " []")
s.same("each once", len(wrapped), 4)
s.has("one that is told to end is `canceled` to the model, so nobody may do that for want of memory", ended, "canceled")
s.has("so has one that is killed", killed, "code 137")
s.same("and the turn goes on", (end["stopReason"], read(f"{WORK}/late.txt")), ("end_turn", "late\n"))
a.close()

b = s.app("b", env={"BASH_ENV": shell})
other, _ = s.open(b)
s.say(b, other, script([run("echo without")], [say("end")]))
s.has("without the user's service manager it runs all the same", s.model.outputs()[-1], "code 0", "without")
s.same("and nothing is asked of one", len(read(told).splitlines()), 4)
b.close()
s.end()
