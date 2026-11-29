use std::process::Command;

fn check(helper: &str, checks: &str) {
    let directory = tempfile::tempdir().expect("guest helper fixture directory");
    let source = helper
        .split("if __name__ == '__main__':")
        .next()
        .expect("guest helper declarations");
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-c")
            .arg(format!("{source}\n{checks}"))
            .arg(directory.path()),
    )
    .expect("guest helper fixture process");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

const SYNC: &str = include_str!("../assets/cm-session-sync");
const MOUNT: &str = include_str!("../assets/cm-session-mount");

#[test]
fn raw_import_preserves_metadata_occurrences_and_original_time() {
    check(
        SYNC,
        r#"
root = os.path.realpath(sys.argv[1])
sid = str(uuid.uuid4())
key = project_key(root)
parent = os.open(root, DIRECTORY)
def line(value): return json.dumps(value, ensure_ascii=False).encode() + b'\n'
message = {'type':'user','uuid':str(uuid.uuid4()),'sessionId':sid,'cwd':root,'timestamp':'2026-10-01T00:00:00Z','message':{'content':'owned'}}
a = {'type':'custom-title','sessionId':sid,'customTitle':'A'}
b = dict(a, customTitle='B')
original = line(message) + line(a) + line(b) + line(a)
with open(root+'/source','wb') as f: f.write(original)
os.utime(root+'/source', ns=(1700000000000000000,1700000000123456789))
source, _ = open_file(parent, 'source')
target, created = open_file(parent, 'target', True)
try:
 incoming = scan(source, sid, key, [root])
 existing = scan(target, sid, key, [root], True)
 assert merge(source,target,incoming,existing,created) == (True,0)
 assert open(root+'/target','rb').read() == original
 assert os.stat(root+'/target').st_mtime_ns == os.stat(root+'/source').st_mtime_ns
 before = os.stat(root+'/target').st_mtime_ns
 assert merge(source,target,scan(source,sid,key,[root]),scan(target,sid,key,[root])) == (False,0)
 assert os.stat(root+'/target').st_mtime_ns == before
 with open(root+'/source','ab') as f: f.write(line(b)+line(a))
 assert merge(source,target,scan(source,sid,key,[root]),scan(target,sid,key,[root])) == (True,0)
 assert open(root+'/target','rb').read() == original+line(b)+line(a)
 changed = dict(message, message={'content':'conflicting version'})
 with open(root+'/conflict','wb') as f: f.write(line(changed))
 conflict, _ = open_file(parent,'conflict')
 try:
  current = open(root+'/target','rb').read()
  assert merge(conflict,target,scan(conflict,sid,key,[root]),scan(target,sid,key,[root])) == (False,1)
  assert open(root+'/target','rb').read() == current
 finally: os.close(conflict)
 with open(root+'/branch','wb') as f:f.write(line(message)+line(a)+line(dict(b,customTitle='different branch')))
 branch,_=open_file(parent,'branch')
 try:
  current=open(root+'/target','rb').read()
  assert merge(branch,target,scan(branch,sid,key,[root]),scan(target,sid,key,[root])) == (False,1)
  assert open(root+'/target','rb').read()==current
 finally:os.close(branch)
finally:
 os.close(source); os.close(target); os.close(parent)
"#,
    );
}

#[test]
fn large_transcript_streams_beyond_the_old_limit_and_rejects_incomplete_lines() {
    check(
        SYNC,
        r#"
root = os.path.realpath(sys.argv[1])
parent = os.open(root,DIRECTORY)
sid = str(uuid.uuid4())
with open(root+'/large','wb') as f:
 for number in range(130):
  value={'type':'user','uuid':str(uuid.uuid4()),'sessionId':sid,'cwd':root,'message':{'content':'x'*(1024*1024)},'number':number}
  f.write(json.dumps(value).encode()+b'\n')
assert os.stat(root+'/large').st_size > 128*1024*1024
source, _ = open_file(parent,'large')
target, created = open_file(parent,'copy',True)
try:
 assert merge(source,target,scan(source,sid,project_key(root),[root]),scan(target,sid,project_key(root),[root],True),created)==(True,0)
 def digest(path):
  result=hashlib.sha256()
  with open(path,'rb') as f:
   while True:
    data=f.read(1024*1024)
    if not data: break
    result.update(data)
  return result.digest()
 assert digest(root+'/large') == digest(root+'/copy')
 with open(root+'/partial','wb') as f: f.write(b'{"type":"user"}')
 partial,_=open_file(parent,'partial')
 try:
  try:
   scan(partial,sid,project_key(root),[root])
   raise AssertionError('partial line accepted')
  except ValueError: pass
 finally: os.close(partial)
 LINE_LIMIT=1024
 try:
  scan(source,sid,project_key(root),[root])
  raise AssertionError('oversized line accepted')
 except ValueError: pass
finally:
 os.close(source);os.close(target);os.close(parent)
"#,
    );
}

#[test]
fn historical_scratch_cwds_follow_only_the_initial_authorized_project() {
    check(
        SYNC,
        r#"
root=os.path.realpath(sys.argv[1])
project=root+'/shared'; outside=root+'/outside'
os.mkdir(project);os.mkdir(outside)
parent=os.open(root,DIRECTORY)
sid=str(uuid.uuid4())
def row(cwd):return {'type':'user','uuid':str(uuid.uuid4()),'sessionId':sid,'cwd':cwd}
def write(name, values):
 with open(root+'/'+name,'wb') as f:
  for value in values:f.write(json.dumps(value).encode()+b'\n')
write('history',[row(project),row(outside+'/deleted-scratch')])
fd,_=open_file(parent,'history')
try:scan(fd,sid,project_key(project),[project])
finally:os.close(fd)
for name,values in [('foreign',[row(outside),row(project)]),('wrong-id',[row(project),dict(row(project),sessionId=str(uuid.uuid4()))])]:
 write(name,values)
 fd,_=open_file(parent,name)
 try:
  try:
   scan(fd,sid,project_key(project),[project])
   raise AssertionError('foreign session accepted')
  except ValueError:pass
 finally:os.close(fd)
assert not os.path.exists(outside+'/deleted-scratch')
RECORD_LIMIT=1
fd,_=open_file(parent,'history')
try:
 try:
  scan(fd,sid,project_key(project),[project])
  raise AssertionError('record count limit ignored')
 except ValueError:pass
finally:os.close(fd)
os.close(parent)
"#,
    );
}

#[test]
fn exact_title_sidecars_use_a_private_baseline_and_preserve_conflicts() {
    check(
        SYNC,
        r#"
root=os.path.realpath(sys.argv[1])
os.mkdir(root+'/native');os.mkdir(root+'/staged')
native=os.open(root+'/native',DIRECTORY);staged=os.open(root+'/staged',DIRECTORY)
sid=str(uuid.uuid4());os.mkdir(root+'/native/'+sid)
def write(path,title):
 with open(path,'wb') as f:f.write(json.dumps({'customTitle':title}).encode())
local=root+'/native/'+sid+'/custom-title.json'
remote=root+'/staged/'+sid+'/custom-title.json'
write(local,'A')
os.utime(local,ns=(1700000000000000000,1700000000000000000))
try:
 assert sync_title(native,staged,sid)==0
 assert open(local,'rb').read()==open(remote,'rb').read()
 assert os.stat(local).st_mtime_ns==os.stat(remote).st_mtime_ns
 assert os.path.isfile(root+'/staged/'+sid+'/.cm-title-sync.json')
 assert not os.path.exists(root+'/native/'+sid+'/.cm-title-sync.json')
 write(remote,'B')
 assert sync_title(native,staged,sid)==0
 assert json.load(open(local))['customTitle']=='B'
 write(local,'A')
 assert sync_title(native,staged,sid)==0
 assert json.load(open(remote))['customTitle']=='A'
 write(local,'failed publication')
 previous=open(remote,'rb').read();real_write=os.write
 def refused_write(*args):raise OSError('owned publication failure')
 os.write=refused_write
 try:
  try:
   sync_title(native,staged,sid)
   raise AssertionError('failed title publication accepted')
  except OSError:pass
 finally:os.write=real_write
 assert open(remote,'rb').read()==previous
 assert not any(name.startswith('.cm-title-publish-') for name in os.listdir(root+'/staged/'+sid))
 write(local,'A');assert sync_title(native,staged,sid)==0
 write(remote,'remote change');write(local,'native change')
 left=open(local,'rb').read();right=open(remote,'rb').read()
 assert sync_title(native,staged,sid)==1
 assert open(local,'rb').read()==left and open(remote,'rb').read()==right
 title_parent=child(staged,sid)
 try:
  os.unlink('custom-title.json',dir_fd=title_parent)
  os.symlink(local,remote)
  try:
   read_title(title_parent)
   raise AssertionError('linked title accepted')
  except OSError:pass
  os.unlink(remote);os.link(local,remote)
  try:
   read_title(title_parent)
   raise AssertionError('hardlinked title accepted')
  except ValueError:pass
  os.unlink(remote)
 finally:os.close(title_parent)
 for invalid in [{'customTitle':'ok','extra':True},{'customTitle':'bad\nline'},{'customTitle':'x'*4097}]:
  with open(remote,'w') as f:json.dump(invalid,f)
  title_parent=child(staged,sid)
  try:
   try:
    read_title(title_parent)
    raise AssertionError('unbounded title accepted')
   except ValueError:pass
  finally:os.close(title_parent)
finally:os.close(native);os.close(staged)
"#,
    );
}

#[test]
fn sidecar_mounts_refuse_other_paths_and_preserve_existing_native_titles() {
    check(
        MOUNT,
        r#"
root=os.path.realpath(sys.argv[1]);ROOT=root+'/markers'
os.mkdir(ROOT,0o700)
home=root+'/home'; project='-owned';sid=str(uuid.uuid4())
name=sid+'/custom-title.json'
source=root+'/sessions-projects/'+project+'/'+sid
native=home+'/.claude/projects/'+project+'/'+sid
os.makedirs(source);os.makedirs(native)
with open(os.path.dirname(source)+'/'+sid+'.jsonl','wb') as f:f.write(b'{}\n')
with open(source+'/custom-title.json','w') as f:json.dump({'customTitle':'imported'},f)
with open(native+'/custom-title.json','w') as f:json.dump({'customTitle':'original native'},f)
before=open(native+'/custom-title.json','rb').read()
def forbidden(*args):raise AssertionError('native sidecar was replaced')
bind_files=forbidden;detach_file=forbidden
operate('bind',root,home,pwd.getpwuid(os.geteuid()).pw_name,project,name)
assert open(native+'/custom-title.json','rb').read()==before
for invalid in [sid+'/other.json',sid+'/subdir/custom-title.json','../'+name,sid+'/../custom-title.json']:
 try:
  session_name(invalid)
  raise AssertionError('unexpected sidecar path accepted')
 except ValueError:pass
assert not os.path.exists(ROOT+'/'+project+'/'+sid+'-custom-title.json')
"#,
    );
}

#[test]
fn already_bound_transcripts_skip_body_reads_but_still_sync_titles() {
    let helper = SYNC.replace(
        "staging = '/mnt/cm/sessions-projects'",
        "staging = os.path.join(root, 'stage')",
    );
    check(
        &helper,
        r#"
root=os.path.realpath(sys.argv[1]);project=root+'/shared'
base=root+'/home/.claude/projects';stage=root+'/stage'
os.makedirs(project);os.makedirs(base);os.makedirs(stage)
os.environ['HOME']=root+'/home'
key=project_key(project);sid=str(uuid.uuid4());name=sid+'.jsonl'
os.mkdir(base+'/'+key);os.mkdir(stage+'/'+key)
with open(base+'/'+key+'/'+name,'wb') as f:f.write(b'not read by the bound-file fast path\n')
original_open=open_file
calls=[]
def pinned_open(parent,name_arg,create=False):
 if os.fstat(parent).st_ino==os.stat(stage+'/'+key).st_ino:
  fd=os.open(base+'/'+key+'/'+name_arg,os.O_RDONLY|FLAGS)
  regular(fd)
  return fd,False
 return original_open(parent,name_arg,create)
def body_read(*args):raise AssertionError('bound transcript body was scanned')
def title_check(native,staged,sid_arg):
 assert sid_arg==sid
 calls.append(True)
 return 0
open_file=pinned_open;scan=body_read;sync_title=title_check
sys.argv=['cm-session-sync',json.dumps([project])]
main()
assert calls==[True]
"#,
    );
}

#[test]
fn owned_sidecar_removal_uses_its_own_verified_marker() {
    check(
        MOUNT,
        r#"
root=os.path.realpath(sys.argv[1]);ROOT=root+'/markers'
os.mkdir(ROOT,0o700)
home=root+'/home';project='-owned';sid=str(uuid.uuid4())
os.mkdir(home)
name=sid+'/custom-title.json';owner=pwd.getpwuid(os.geteuid()).pw_name
source_parent=root+'/sessions-projects/'+project+'/'+sid
os.makedirs(source_parent)
source_path=source_parent+'/custom-title.json'
with open(os.path.dirname(source_parent)+'/'+sid+'.jsonl','wb') as f:f.write(b'{}\n')
with open(source_path,'w') as f:json.dump({'customTitle':'owned import'},f)
source_inode=os.stat(source_path).st_ino
native=home+'/.claude/projects/'+project+'/'+sid+'/custom-title.json'
saved=root+'/placeholder'
main_marker=ROOT+'/'+project+'/'+sid+'.jsonl'
def mount_identity(fd):return 123 if os.fstat(fd).st_ino==source_inode else 1
def bind(source,target):
 assert os.fstat(source).st_ino==source_inode
 assert regular(target).st_size==0
 os.rename(native,saved)
 os.rename(source_path,native)
def detach(target):
 assert os.fstat(target).st_ino==source_inode
 os.rename(native,source_path)
 os.rename(saved,native)
mount_id=mount_identity;bind_files=bind;detach_file=detach
if sys.platform!='linux':cached_identity=os.fstat
operate('bind',root,home,owner,project,name)
assert json.load(open(native))['customTitle']=='owned import'
marker=ROOT+'/'+project+'/'+sid+'-custom-title.json'
assert json.load(open(marker))['sourceInode']==source_inode
with open(main_marker,'wb') as f:f.write(b'unrelated main marker')
operate('remove',root,home,owner,project,name,native)
assert not os.path.exists(native) and not os.path.exists(marker)
assert open(main_marker,'rb').read()==b'unrelated main marker'
assert json.load(open(source_path))['customTitle']=='owned import'
"#,
    );
}

#[test]
fn existing_message_variants_are_idempotent_and_unknown_variants_are_preserved() {
    check(
        SYNC,
        r#"
root=os.path.realpath(sys.argv[1]);parent=os.open(root,DIRECTORY)
sid=str(uuid.uuid4());message_id=str(uuid.uuid4());key=project_key(root)
def row(text):return {'type':'assistant','uuid':message_id,'sessionId':sid,'cwd':root,'message':{'role':'assistant','content':text}}
def encode(value):return json.dumps(value,ensure_ascii=False).encode()+b'\n'
a,b,c=map(row,['known A','known B','new C'])
original=encode(a)+encode(b)
for name in ['source','target']:
 with open(root+'/'+name,'wb') as f:f.write(original)
source,_=open_file(parent,'source');target,_=open_file(parent,'target',True)
try:
 incoming=scan(source,sid,key,[root]);existing=scan(target,sid,key,[root])
 assert len(existing['fingerprints'][('message','assistant',message_id)])==2
 assert merge(source,target,incoming,existing)==(False,0)
 assert open(root+'/source','rb').read()==original
 assert open(root+'/target','rb').read()==original
 with open(root+'/source','ab') as f:f.write(encode(c))
 assert merge(source,target,scan(source,sid,key,[root]),scan(target,sid,key,[root]))==(False,1)
 assert open(root+'/source','rb').read()==original+encode(c)
 assert open(root+'/target','rb').read()==original
finally:os.close(source);os.close(target);os.close(parent)
"#,
    );
}
