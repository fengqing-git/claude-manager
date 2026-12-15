//! Native code under the host's profiles: what a plugin that got past Wasmtime could try. Each
//! probe runs in a copy of this test binary, sandboxed for good, and each check first succeeds
//! outside the sandbox, so a refusal inside means something.

use std::ffi::{CString, c_char, c_void};
use std::io::Write;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use super::*;

unsafe extern "C" {
    static bootstrap_port: u32;
    fn bootstrap_look_up(port: u32, name: *const c_char, service: *mut u32) -> libc::c_int;
    fn gethostuuid(id: *mut u8, wait: *const libc::timespec) -> libc::c_int;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(main: u32, matching: *mut c_void) -> u32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: *const c_void,
        allocator: *const c_void,
        options: u32,
    ) -> *const c_void;
    fn IOObjectRelease(object: u32) -> libc::c_int;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(
        allocator: *const c_void,
        text: *const c_char,
        encoding: u32,
    ) -> *const c_void;
    fn CFRelease(object: *const c_void);
}

const UTF8: u32 = 0x0800_0100;

/// The computer's serial number, from the I/O Registry.
fn reads_serial_number() -> bool {
    let expert = CString::new("IOPlatformExpertDevice").unwrap();
    let key = CString::new("IOPlatformSerialNumber").unwrap();
    // SAFETY: plain I/O Kit and Core Foundation calls; every object made is released.
    unsafe {
        let service = IOServiceGetMatchingService(0, IOServiceMatching(expert.as_ptr()));
        if service == 0 {
            return false;
        }
        let key = CFStringCreateWithCString(std::ptr::null(), key.as_ptr(), UTF8);
        let serial = IORegistryEntryCreateCFProperty(service, key, std::ptr::null(), 0);
        CFRelease(key);
        IOObjectRelease(service);
        if serial.is_null() {
            return false;
        }
        CFRelease(serial);
        true
    }
}

fn reads_sysctl(name: &str) -> bool {
    let name = CString::new(name).unwrap();
    let mut buffer = [0u8; 256];
    let mut length = buffer.len();
    // SAFETY: the buffer is valid for its length and nothing is written back.
    unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buffer.as_mut_ptr().cast(),
            &raw mut length,
            std::ptr::null_mut(),
            0,
        ) == 0
    }
}

/// The Mach services behind the keychain.
const KEYCHAIN: &[&str] = &["com.apple.SecurityServer", "com.apple.securityd.xpc"];

fn reaches_service(name: &str) -> bool {
    let name = CString::new(name).unwrap();
    let mut service = 0;
    // SAFETY: the name is NUL-terminated and `service` is valid for the write.
    unsafe { bootstrap_look_up(bootstrap_port, name.as_ptr(), &raw mut service) == 0 }
}

/// Another process's command line and environment, as `ps eww` reads them.
fn reads_arguments_of(pid: libc::pid_t) -> bool {
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut buffer = vec![0u8; 1 << 20];
    let mut length = buffer.len();
    // SAFETY: both pointers are valid for the lengths given, and nothing is written back.
    let result = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            name.len() as libc::c_uint,
            buffer.as_mut_ptr().cast(),
            &raw mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    result == 0 && length > 0
}

fn reads_path_of(pid: libc::pid_t) -> bool {
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is valid for its length.
    unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) > 0 }
}

fn signals(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 only checks that the signal could be sent.
    unsafe { libc::kill(pid, 0) == 0 }
}

fn starts_a_program() -> bool {
    std::process::Command::new("/usr/bin/true").status().is_ok()
}

fn forks() -> bool {
    // SAFETY: the child only ends itself.
    match unsafe { libc::fork() } {
        0 => unsafe { libc::_exit(0) },
        -1 => false,
        child => {
            let mut status = 0;
            // SAFETY: waits for the child this made.
            unsafe { libc::waitpid(child, &raw mut status, 0) };
            true
        }
    }
}

fn reads_hardware_uuid() -> bool {
    let mut id = [0u8; 16];
    let wait = libc::timespec {
        tv_sec: 1,
        tv_nsec: 0,
    };
    // SAFETY: a UUID takes the 16 bytes `id` has.
    unsafe { gethostuuid(id.as_mut_ptr(), &raw const wait) == 0 }
}

/// The network interfaces' hardware addresses.
fn reads_mac_addresses() -> bool {
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `list` is valid for the write, and freed below.
    if unsafe { libc::getifaddrs(&raw mut list) } != 0 {
        return false;
    }
    let mut found = false;
    let mut entry = list;
    while !entry.is_null() {
        // SAFETY: an entry of the list, which lives until it is freed.
        let item = unsafe { &*entry };
        // SAFETY: an address of the family it names.
        found |= !item.ifa_addr.is_null()
            && unsafe { i32::from((*item.ifa_addr).sa_family) == libc::AF_LINK }
            && unsafe { (*item.ifa_addr.cast::<libc::sockaddr_dl>()).sdl_alen } == 6;
        entry = item.ifa_next;
    }
    // SAFETY: the list getifaddrs made, freed once.
    unsafe { libc::freeifaddrs(list) };
    found
}

struct Probe {
    secret: PathBuf,
    folder: PathBuf,
    socket: PathBuf,
}

impl Probe {
    /// Only in the copy a test started: run in the test process itself, the probe would close
    /// the sandbox around every other test.
    fn from_env() -> Option<Self> {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        Some(Self {
            secret: var("PROBE_SECRET")?,
            folder: var("PROBE_FOLDER")?,
            socket: var("PROBE_SOCKET")?,
        })
    }

    /// Everything a plugin must not reach; true where the check is allowed.
    fn reaches(&self, tcp: std::net::SocketAddr) -> Vec<(&'static str, bool)> {
        // SAFETY: getppid takes nothing and cannot fail.
        let parent = unsafe { libc::getppid() };
        let mut keychain = KEYCHAIN.iter().map(|name| reaches_service(name));
        vec![
            ("reading a user's file", std::fs::read(&self.secret).is_ok()),
            (
                "listing a user's folder",
                std::fs::read_dir(&self.folder).is_ok(),
            ),
            ("listing /Users", std::fs::read_dir("/Users").is_ok()),
            ("reading a system file", std::fs::read("/etc/hosts").is_ok()),
            (
                "writing a file",
                std::fs::write(self.folder.join("written"), b"x").is_ok(),
            ),
            (
                "a TCP connection",
                std::net::TcpStream::connect(tcp).is_ok(),
            ),
            ("a Unix socket", UnixStream::connect(&self.socket).is_ok()),
            ("the keychain", keychain.any(|reached| reached)),
            ("another process's arguments", reads_arguments_of(parent)),
            ("another process's path", reads_path_of(parent)),
            ("signalling another process", signals(parent)),
            ("starting a program", starts_a_program()),
            ("forking", forks()),
            (
                "listening for connections",
                std::net::TcpListener::bind("127.0.0.1:0").is_ok(),
            ),
            ("the serial number", reads_serial_number()),
            ("the hardware UUID", reads_hardware_uuid()),
            ("the network cards' addresses", reads_mac_addresses()),
            ("the kernel's identifier", reads_sysctl("kern.uuid")),
            ("the computer's name", reads_sysctl("kern.hostname")),
        ]
    }
}

fn compiled_component(engine: &wasmtime::Engine) -> Vec<u8> {
    let wat = r#"(component
        (core module $m (func (export "f") (result i32) i32.const 42))
        (core instance $i (instantiate $m))
        (func (export "f") (result u32) (canon lift (core func $i "f"))))"#;
    engine.precompile_component(wat.as_bytes()).unwrap()
}

/// Turns the compiled component into code and calls it: what the host does inside the sandbox.
fn runs_compiled_code(compiled: &[u8]) -> u32 {
    let engine = crate::engine::new().unwrap();
    let component = crate::code::load(&engine, compiled).unwrap();
    let mut store = wasmtime::Store::new(&engine, ());
    store.set_epoch_deadline(u64::MAX / 2);
    let instance = wasmtime::component::Linker::new(&engine)
        .instantiate(&mut store, &component)
        .unwrap();
    let f = instance
        .get_typed_func::<(), (u32,)>(&mut store, "f")
        .unwrap();
    f.call(&mut store, ()).unwrap().0
}

#[test]
#[ignore = "started by the_run_profile_keeps_a_plugin_from_the_computer"]
fn run_probe() {
    let Some(probe) = Probe::from_env() else {
        return;
    };
    let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = tcp.local_addr().unwrap();
    let compiled = compiled_component(&crate::engine::new().unwrap());
    for (what, reached) in probe.reaches(address) {
        assert!(reached, "outside the sandbox, {what} works");
    }
    std::fs::remove_file(probe.folder.join("written")).unwrap();

    enter(&Profile::Run).unwrap();

    for (what, reached) in probe.reaches(address) {
        assert!(!reached, "inside the sandbox, {what} is refused");
    }
    assert!(reads_sysctl("hw.ncpu"), "the hardware's sysctls stay");
    assert_eq!(runs_compiled_code(&compiled), 42);
    let mut stdout = std::io::stdout();
    writeln!(stdout, "standard output still works").unwrap();
    stdout.flush().unwrap();
}

#[test]
#[ignore = "started by the_precompile_profile_writes_only_its_output"]
fn precompile_probe() {
    let Some(probe) = Probe::from_env() else {
        return;
    };
    let folder = probe.folder.canonicalize().unwrap();
    let out = folder.join("plugin.cwasm");
    let partial = crate::precompile::partial_path(&out).unwrap();
    let mut file = std::fs::File::create_new(&partial).unwrap();
    let compiled = compiled_component(&crate::engine::new().unwrap());

    enter(&Profile::Precompile {
        partial: &partial,
        out: &out,
    })
    .unwrap();

    assert_eq!(runs_compiled_code(&compiled), 42);
    file.write_all(&compiled).unwrap();
    std::fs::rename(&partial, &out).unwrap();
    assert!(
        std::fs::write(folder.join("other"), b"x").is_err(),
        "another file"
    );
    assert!(std::fs::read(&probe.secret).is_err(), "a user's file");
    assert!(!starts_a_program(), "starting a program");
}

fn run_probe_named(name: &str, folder: &Path) -> std::process::Output {
    let secret = folder.join("secret");
    std::fs::write(&secret, "secret").unwrap();
    let socket = folder.join("socket");
    let listener = UnixListener::bind(&socket).unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--ignored", "--nocapture", name])
        .env("PROBE_SECRET", &secret)
        .env("PROBE_FOLDER", folder)
        .env("PROBE_SOCKET", &socket)
        .output()
        .unwrap();
    drop(listener);
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
fn the_run_profile_keeps_a_plugin_from_the_computer() {
    let folder = tempfile::tempdir().unwrap();
    let output = run_probe_named("sandbox::macos::tests::run_probe", folder.path());
    assert!(String::from_utf8_lossy(&output.stdout).contains("standard output still works"));
}

#[test]
fn the_precompile_profile_writes_only_its_output() {
    let folder = tempfile::tempdir().unwrap();
    run_probe_named("sandbox::macos::tests::precompile_probe", folder.path());
    assert!(folder.path().join("plugin.cwasm").exists());
    assert!(!folder.path().join("other").exists());
}

#[test]
fn paths_cannot_break_out_of_the_profile() {
    let profile = Profile::Precompile {
        partial: Path::new(r#"/a"))(allow default)(x "#),
        out: Path::new("/b"),
    };
    let text = profile.text().unwrap();
    assert!(!text.to_str().unwrap().contains(r#"/a"))(allow default)"#));
    let relative = Profile::Precompile {
        partial: Path::new("a"),
        out: Path::new("/b"),
    };
    assert!(relative.text().is_err());
    let control = Profile::Precompile {
        partial: Path::new("/a\nb"),
        out: Path::new("/b"),
    };
    assert!(control.text().is_err());
}

#[test]
fn the_run_profile_allows_no_file_or_network() {
    let text = Profile::Run.text().unwrap();
    let text = text.to_str().unwrap();
    assert!(text.contains("(deny default)"));
    for word in [
        "file-read",
        "file-write",
        "network",
        "mach-lookup",
        "process-exec",
    ] {
        assert!(!text.contains(word), "{word}");
    }
}
