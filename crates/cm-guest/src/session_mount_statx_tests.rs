use std::process::Command;

const HELPER: &str = include_str!("../assets/cm-session-mount");

fn python(checks: &str, directory: &std::path::Path) {
    let source = HELPER
        .split("if __name__ == '__main__':")
        .next()
        .expect("the helper contains source code");
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-c")
            .arg(format!("{source}\n{checks}"))
            .arg(directory),
    )
    .expect("Python runs the isolated helper checks");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn cached_identity_checks_the_linux_abi_mask_and_syscall_errors() {
    let directory = tempfile::tempdir().unwrap();
    python(
        r#"
import struct
from types import SimpleNamespace
mask, failure = 0x105, None
class Call:
 def __call__(self, fd, path, flags, requested, result):
  assert fd == 123 and path == b'' and flags == 0x5100 and requested == 0x105
  assert ctypes.sizeof(result) == 256
  if failure is not None:
   ctypes.set_errno(failure)
   return -1
  data = bytearray(256)
  for offset, kind, value in [(0,'I',mask),(16,'I',1),(28,'H',stat.S_IFREG|0o600),(32,'Q',(1<<63)+42),(136,'I',2),(140,'I',7)]:
   struct.pack_into('='+kind,data,offset,value)
  ctypes.memmove(result,bytes(data),256)
  return 0
call = Call()
def library(name, use_errno):
 assert name is None and use_errno is True
 return SimpleNamespace(statx=call)
ctypes.CDLL = library
found = cached_identity(123)
assert found.st_dev == os.makedev(2,7) and found.st_ino == (1<<63)+42
assert stat.S_ISREG(found.st_mode) and found.st_nlink == 1
assert not hasattr(found,'st_size')
for missing in [0,0x104,0x101,0x5]:
 mask = missing
 try:cached_identity(123);raise AssertionError('incomplete identity accepted')
 except ValueError:pass
mask = 0x105
for number in [errno.ENOENT,errno.EACCES,errno.ENOSYS]:
 failure = number
 try:cached_identity(123);raise AssertionError('syscall failure accepted')
 except OSError as error:assert error.errno == number
ctypes.CDLL = lambda *args,**kwargs:SimpleNamespace()
try:cached_identity(123);raise AssertionError('missing statx accepted')
except OSError as error:assert error.errno == errno.ENOSYS
"#,
        directory.path(),
    );
}

#[test]
fn cached_metadata_cannot_authorize_deleting_changed_native_placeholders() {
    let directory = tempfile::tempdir().unwrap();
    python(
        r#"
from types import SimpleNamespace
os.umask(0o077)
root = os.path.realpath(sys.argv[1])
ROOT = root + '/markers'
os.mkdir(ROOT,0o700)
owner = pwd.getpwuid(os.geteuid()).pw_name
def forbidden_detach(fd):raise AssertionError('native file was detached')
detach_file = forbidden_detach
for kind in ['written','replaced','hardlink','symlink']:
 home = root + '/home-' + kind
 project = '-owned-' + kind
 destination = home + '/.claude/projects/' + project
 os.makedirs(destination,mode=0o700)
 os.mkdir(ROOT+'/'+project,0o700)
 name = str(uuid.uuid4())+'.jsonl'
 path = destination+'/'+name
 with open(path,'xb'):pass
 original = os.stat(path)
 parent = open_tree(ROOT+'/'+project,private=True)
 try:marker_write(parent,name,{'device':original.st_dev,'inode':original.st_ino})
 finally:os.close(parent)
 cached_identity = lambda fd:SimpleNamespace(st_dev=original.st_dev,st_ino=original.st_ino,st_mode=stat.S_IFREG,st_nlink=1,st_size=0)
 outside = root+'/preserved-'+kind
 with open(outside,'wb') as stream:stream.write(b'preserve native bytes')
 if kind == 'written':
  with open(path,'wb') as stream:stream.write(b'preserve native bytes')
 elif kind == 'replaced':
  os.rename(path,path+'-original')
  os.rename(outside,path)
 elif kind == 'hardlink':
  os.link(path,path+'-extra-link')
 else:
  os.unlink(path);os.symlink(outside,path)
 try:operate('remove',root,home,owner,project,name);raise AssertionError('changed native placeholder accepted')
 except (OSError,ValueError):pass
 assert os.path.lexists(path) and os.path.exists(ROOT+'/'+project+'/'+name)
 if kind != 'hardlink':assert open(path,'rb').read()==b'preserve native bytes'
"#,
        directory.path(),
    );
}
