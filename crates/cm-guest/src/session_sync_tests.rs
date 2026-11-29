use std::process::Command;

#[test]
fn native_sync_keeps_private_transcripts_local_and_merges_only_authorized_projects() {
    let temporary = tempfile::tempdir().unwrap();
    let mut source = include_str!("../assets/cm-session-sync")
        .replace("if __name__ == '__main__':\n    main()", "");
    source.push_str(r#"
import tempfile
root = os.path.realpath(sys.argv[1])
project = os.path.join(root, 'shared')
private = os.path.join(root, 'private')
base = os.path.join(root, 'home', '.claude', 'projects')
stage = os.path.join(root, 'stage')
for path in [project, private, base, stage]: os.makedirs(path)
os.environ['HOME'] = os.path.join(root, 'home')
def row(cwd, sid, text):
 return {'type':'user','uuid':str(uuid.uuid4()),'sessionId':sid,'cwd':cwd,'message':{'role':'user','content':text}}
def write(path, rows):
 os.makedirs(os.path.dirname(path),exist_ok=True)
 with open(path,'wb') as f:
  for item in rows: f.write(json.dumps(item).encode()+b'\n')
sid, hidden = str(uuid.uuid4()), str(uuid.uuid4())
native = os.path.join(base, project_key(project),sid+'.jsonl')
remote = os.path.join(stage, project_key(project),sid+'.jsonl')
local = row(project,sid,'VM')
host = row(project,sid,'host')
write(native,[local])
write(remote,[host])
private_file = os.path.join(base,project_key(private),hidden+'.jsonl')
write(private_file,[row(private,hidden,'private')])
original_private = open(private_file,'rb').read()
main.__globals__['__unused'] = None
sys.argv = ['cm-session-sync',json.dumps([project])]
main()
assert len(open(native,'rb').readlines()) == 2
assert len(open(remote,'rb').readlines()) == 2
assert open(private_file,'rb').read() == original_private
assert not os.path.exists(os.path.join(stage,project_key(private)))
main()
assert len(open(native,'rb').readlines()) == 2
assert len(open(remote,'rb').readlines()) == 2
# A newly created VM session becomes available to the host synchronizer.
new = str(uuid.uuid4())
write(os.path.join(base,project_key(project),new+'.jsonl'),[row(project,new,'new VM')])
main()
assert os.path.isfile(os.path.join(stage,project_key(project),new+'.jsonl'))
assert project_key('/a/😀') == '-a---'
# A destination replaced with a hard link or symlink is rejected without changing its target.
fd=os.open(os.path.dirname(native),os.O_RDONLY|os.O_DIRECTORY)
try:
 linked='linked.jsonl'
 os.link(native,os.path.join(os.path.dirname(native),linked))
 before=open(native,'rb').read()
 try:
  open_file(fd,linked,True)
  raise AssertionError('hard link accepted')
 except ValueError: pass
 assert open(native,'rb').read()==before
 os.unlink(os.path.join(os.path.dirname(native),linked))
 os.symlink(native,os.path.join(os.path.dirname(native),linked))
 try:
  open_file(fd,linked,True)
  raise AssertionError('symbolic link accepted')
 except OSError: pass
 assert open(native,'rb').read()==before
finally: os.close(fd)
"#);
    source = source.replace(
        "staging = '/mnt/cm/sessions-projects'",
        "staging = os.path.join(root, 'stage')",
    );
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-c")
            .arg(source)
            .arg(temporary.path()),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn mount_helper_refuses_links_and_only_removes_the_owned_empty_placeholder() {
    let directory = tempfile::tempdir().unwrap();
    let mut source = include_str!("../assets/cm-session-mount");
    source = source.split("if __name__ == '__main__':").next().unwrap();
    let attacks = r#"
root = os.path.realpath(sys.argv[1])
parent_path = os.path.join(root,'native')
private_path = os.path.join(root,'quarantine')
os.mkdir(parent_path,0o700)
os.mkdir(private_path,0o700)
parent = open_tree(parent_path)
quarantine = open_tree(private_path)
try:
 target = 'placeholder.jsonl'
 fd = os.open(target,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600,dir_fd=parent)
 found = regular(fd)
 os.close(fd)
 marker = {'device':found.st_dev,'inode':found.st_ino}
 cleanup(parent,target,marker,quarantine)
 assert not os.path.exists(os.path.join(parent_path,target))
 # A different inode with data is never deleted.
 outside = os.path.join(root,'outside')
 with open(outside,'wb') as f: f.write(b'preserve')
 os.link(outside,os.path.join(parent_path,target))
 try: cleanup(parent,target,marker,quarantine)
 except ValueError: pass
 assert open(outside,'rb').read() == b'preserve'
 assert os.path.exists(os.path.join(parent_path,target))
 os.unlink(target,dir_fd=parent)
 os.symlink(outside,os.path.join(parent_path,target))
 try: cleanup(parent,target,marker,quarantine)
 except OSError: pass
 assert os.path.islink(os.path.join(parent_path,target))
 assert open(outside,'rb').read() == b'preserve'
 # Every ancestor is opened without following links.
 os.symlink(parent_path,os.path.join(root,'alias'))
 try:
  open_tree(os.path.join(root,'alias','child'),True)
  raise AssertionError('linked ancestor was accepted')
 except OSError: pass
 assert not os.path.exists(os.path.join(parent_path,'child'))
 # Renaming a pinned parent cannot redirect cleanup to an attacker replacement.
 os.unlink(target,dir_fd=parent)
 fd=os.open(target,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600,dir_fd=parent)
 own=regular(fd);os.close(fd)
 os.rename(parent_path,parent_path+'-original')
 os.mkdir(parent_path,0o700)
 with open(os.path.join(parent_path,target),'wb') as f: f.write(b'replacement')
 cleanup(parent,target,{'device':own.st_dev,'inode':own.st_ino},quarantine)
 assert open(os.path.join(parent_path,target),'rb').read()==b'replacement'
 assert not os.path.exists(parent_path+'-original/'+target)
finally:
 os.close(parent);os.close(quarantine)
"#;
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-c")
            .arg(format!("{source}\n{attacks}"))
            .arg(directory.path()),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn mount_syscalls_keep_private_descriptors_and_propagate_errors() {
    let directory = tempfile::tempdir().unwrap();
    let source = include_str!("../assets/cm-session-mount")
        .split("if __name__ == '__main__':")
        .next()
        .unwrap();
    let checks = r#"
import errno
path = os.path.join(sys.argv[1], 'file')
fd = os.open(path, os.O_RDWR | os.O_CREAT | os.O_EXCL, 0o600)
calls = []
class Syscall:
 def __call__(self, *args):
  for arg in args:
   if isinstance(arg, bytes) and arg.startswith(b'/proc/self/fd/'):
    number = int(arg.rsplit(b'/', 1)[1])
    assert number == fd and not os.get_inheritable(number)
    regular(number)
  calls.append(args)
  ctypes.set_errno(errno.EPERM)
  return -1
class Libc:
 mount = Syscall()
 umount2 = Syscall()
def library(name, use_errno):
 assert name is None and use_errno is True
 return Libc()
ctypes.CDLL = library
try:
 for operation, args in [(bind_files, (fd, fd)), (detach_file, (fd,))]:
  try:
   operation(*args)
   raise AssertionError('failed syscall accepted')
  except OSError as error:
   assert error.errno == errno.EPERM
 assert len(calls) == 2 and calls[0][3] == 4096 and calls[1][1] == 2
 assert os.path.isfile(path) and os.fstat(fd).st_size == 0
finally:
 os.close(fd)
"#;
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-c")
            .arg(format!("{source}\n{checks}"))
            .arg(directory.path()),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn removal_preserves_unowned_native_files_without_detaching_any_mount() {
    let directory = tempfile::tempdir().unwrap();
    let source = include_str!("../assets/cm-session-mount")
        .split("if __name__ == '__main__':")
        .next()
        .unwrap();
    let checks = r#"
if sys.platform != 'linux': cached_identity = os.fstat
root = os.path.realpath(sys.argv[1])
ROOT = root + '/markers'
home = root + '/home'
project = '-owned-fixture'
name = str(uuid.uuid4()) + '.jsonl'
destination = home + '/.claude/projects/' + project
os.makedirs(destination, mode=0o700)
os.mkdir(ROOT, 0o700)
os.mkdir(ROOT + '/' + project, 0o700)
path = destination + '/' + name
owner = pwd.getpwuid(os.geteuid()).pw_name
def unexpected_detach(fd):
 raise AssertionError('an unverified file was detached')
detach_file = unexpected_detach
with open(path, 'wb') as stream: stream.write(b'preserve native')
try:
 operate('remove', root, home, owner, project, name)
 raise AssertionError('unowned file accepted')
except ValueError: pass
assert open(path, 'rb').read() == b'preserve native'
parent = open_tree(ROOT + '/' + project, private=True)
try:
 found = os.stat(path)
 marker_write(parent, name, {'device':found.st_dev,'inode':found.st_ino})
finally: os.close(parent)
try:
 operate('remove', root, home, owner, project, name)
 raise AssertionError('written placeholder accepted')
except ValueError: pass
assert open(path, 'rb').read() == b'preserve native'
with open(path, 'wb'): pass
operate('remove', root, home, owner, project, name)
assert not os.path.exists(path)
assert not os.path.exists(ROOT + '/' + project + '/' + name)
"#;
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-c")
            .arg(format!("{source}\n{checks}"))
            .arg(directory.path()),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn removal_pins_revoked_files_without_requesting_read_access() {
    let directory = tempfile::tempdir().unwrap();
    let source = include_str!("../assets/cm-session-mount")
        .split("if __name__ == '__main__':")
        .next()
        .unwrap();
    let checks = r#"
import errno
if sys.platform != 'linux': cached_identity = os.fstat
root = os.path.realpath(sys.argv[1])
ROOT = root + '/markers'
home = root + '/home'
project = '-revoked-fixture'
name = str(uuid.uuid4()) + '.jsonl'
destination = home + '/.claude/projects/' + project
os.makedirs(destination, mode=0o700)
os.mkdir(ROOT, 0o700)
os.mkdir(ROOT + '/' + project, 0o700)
path = destination + '/' + name
saved = destination + '/original-empty-placeholder'
with open(path, 'wb'): pass
placeholder = os.stat(path)
os.rename(path, saved)
with open(path, 'wb') as stream: stream.write(b'owned imported history')
mounted = os.stat(path)
native = destination + '/native-preserved'
with open(native, 'wb') as stream: stream.write(b'private native bytes')
parent = open_tree(ROOT + '/' + project, private=True)
try:
 marker_write(parent, name, {'device':placeholder.st_dev,'inode':placeholder.st_ino,
                          'sourceDevice':mounted.st_dev,'sourceInode':mounted.st_ino,'mountId':123})
finally: os.close(parent)
# The test substitutes the kernel operation; the real VZ probe covers O_PATH itself.
PATH = (1 << 28) | os.O_NOFOLLOW
real_open = os.open
requested_path = []
revoked = [True]
def denied_read_open(name_arg, flags, *args, **kwargs):
 parent_fd = kwargs.get('dir_fd')
 if revoked[0] and name_arg == name and parent_fd is not None and os.fstat(parent_fd).st_ino == os.stat(destination).st_ino:
  if flags == FILE:
   raise PermissionError(errno.EACCES, 'revoked file')
  if flags == PATH:
   requested_path.append(True)
   return real_open(name_arg, FILE, *args, **kwargs)
 return real_open(name_arg, flags, *args, **kwargs)
def identity(fd):
 found = os.fstat(fd)
 return 123 if (found.st_dev, found.st_ino) == (mounted.st_dev, mounted.st_ino) else 1
def detach(fd):
 found = regular(fd)
 assert (found.st_dev, found.st_ino) == (mounted.st_dev, mounted.st_ino)
 os.unlink(path)
 os.rename(saved, path)
 revoked[0] = False
os.open = denied_read_open
mount_id = identity
detach_file = detach
try:
 operate('remove', root, home, pwd.getpwuid(os.geteuid()).pw_name, project, name)
finally: os.open = real_open
assert requested_path == [True]
assert not os.path.exists(path) and not os.path.exists(ROOT + '/' + project + '/' + name)
assert open(native, 'rb').read() == b'private native bytes'
"#;
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-c")
            .arg(format!("{source}\n{checks}"))
            .arg(directory.path()),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Runs `checks` after the helper's own code, with a scratch folder as `sys.argv[1]`.
fn run_helper(helper: &str, checks: &str) -> std::process::Output {
    let directory = tempfile::tempdir().expect("a scratch folder");
    let source = helper
        .split("if __name__ == '__main__':")
        .next()
        .expect("the helper contains source code");
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-c")
            .arg(format!("{source}\n{checks}"))
            .arg(directory.path()),
    )
    .expect("Python runs the helper checks");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// A reboot can give the disk another device number (the first boot grows it and its
/// partitions are numbered again): placeholders must still be mounted and removed.
#[test]
fn placeholders_are_mounted_again_after_a_reboot_renumbers_the_disk() {
    let output = run_helper(
        include_str!("../assets/cm-session-mount"),
        r#"
if sys.platform != 'linux': cached_identity = os.fstat
root = os.path.realpath(sys.argv[1])
ROOT = root + '/markers'
home = root + '/home'
project = '-reboot-fixture'
name = str(uuid.uuid4()) + '.jsonl'
os.makedirs(home + '/.claude/projects', mode=0o700)
os.mkdir(ROOT, 0o700)
os.makedirs(root + '/sessions-projects/' + project, mode=0o700)
with open(root + '/sessions-projects/' + project + '/' + name, 'wb') as stream: stream.write(b'{"host":1}\n')
user = pwd.getpwuid(os.geteuid()).pw_name
path = home + '/.claude/projects/' + project + '/' + name
bound, recorded = [], []
def fake_bind(source, target):
 assert regular(target).st_size == 0
 bound.append(os.fstat(target).st_ino)
def fake_record(parent, markers, file_name, marker, source, marker_name=None):
 recorded.append(dict(marker))
bind_files = fake_bind
record_bound = fake_record
def renumber(found):
 markers = open_tree(ROOT + '/' + project, private=True)
 try: marker_write(markers, name, {'device': found.st_dev + 7, 'inode': found.st_ino})
 finally: os.close(markers)
operate('bind', root, home, user, project, name, path)
placeholder = os.stat(path)
assert bound == [placeholder.st_ino]
renumber(placeholder)
operate('bind', root, home, user, project, name, path)
assert bound == [placeholder.st_ino] * 2, bound
assert (recorded[-1]['device'], recorded[-1]['inode']) == (placeholder.st_dev, placeholder.st_ino)
# Another empty file in its place is left unmounted, said, and not a failure.
os.rename(path, path + '.kept')
with open(path, 'wb'): pass
operate('bind', root, home, user, project, name, path)
assert len(bound) == 2
os.unlink(path)
os.rename(path + '.kept', path)
renumber(placeholder)
operate('remove', root, home, user, project, name, path)
assert not os.path.exists(path) and not os.path.exists(ROOT + '/' + project + '/' + name)
"#,
    );
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        said.matches("was replaced, so it was left unmounted")
            .count(),
        1,
        "{said}"
    );
}

/// A title renamed on one side after a reboot still reaches the other side.
#[test]
fn title_sync_survives_a_reboot_that_renumbers_the_disk() {
    run_helper(
        include_str!("../assets/cm-session-sync"),
        r#"
root = os.path.realpath(sys.argv[1])
sid = str(uuid.uuid4())
native_root, staged_root = os.path.join(root, 'native'), os.path.join(root, 'staged')
for base in (native_root, staged_root): os.makedirs(os.path.join(base, sid), mode=0o700)
def title(base, text):
 with open(os.path.join(base, sid, 'custom-title.json'), 'wb') as stream:
  stream.write(json.dumps({'customTitle': text}).encode())
title(native_root, 'Same')
title(staged_root, 'Same')
native, staged = os.open(native_root, DIRECTORY), os.open(staged_root, DIRECTORY)
try:
 assert sync_title(native, staged, sid) == 0
 kept = os.open(sid, DIRECTORY, dir_fd=staged)
 try:
  state = read_state(kept)
  for item in state.values(): item['stamp'][0] += 7
  write_state(kept, state['native'], state['staged'])
 finally: os.close(kept)
 title(native_root, 'Renamed after the reboot')
 assert sync_title(native, staged, sid) == 0
 with open(os.path.join(staged_root, sid, 'custom-title.json'), 'rb') as stream:
  assert json.load(stream)['customTitle'] == 'Renamed after the reboot'
finally:
 os.close(native)
 os.close(staged)
"#,
    );
}
