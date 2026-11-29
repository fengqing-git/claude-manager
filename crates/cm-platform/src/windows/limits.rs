pub fn raise_open_file_limit() -> std::io::Result<u64> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "Windows kernel handles do not have a POSIX RLIMIT_NOFILE",
    ))
}
