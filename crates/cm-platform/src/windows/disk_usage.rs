#![allow(unsafe_code)]
use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io;
use std::mem::size_of;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::time::{Duration, Instant};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_STANDARD_INFO, FileStandardInfo, GetFileInformationByHandle,
    GetFileInformationByHandleEx,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Count {
    Allocated,
    Private,
}
#[derive(Debug)]
pub struct DiskMeter {
    deadline: Instant,
    linked: HashSet<(u32, u64)>,
    is_complete: bool,
}
impl DiskMeter {
    pub fn new(time_limit: Duration) -> Self {
        Self {
            deadline: Instant::now() + time_limit,
            linked: HashSet::new(),
            is_complete: true,
        }
    }
    pub fn is_complete(&self) -> bool {
        self.is_complete
    }
    pub fn measure(&mut self, path: &Path, _count: Count) -> u64 {
        self.walk(path, None, 0)
    }
    fn walk(&mut self, path: &Path, volume: Option<u32>, depth: usize) -> u64 {
        if Instant::now() >= self.deadline || depth > 128 {
            self.is_complete = false;
            return 0;
        }
        let file = match OpenOptions::new()
            .access_mode(0x80)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
        {
            Ok(file) => file,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    self.is_complete = false;
                }
                return 0;
            }
        };
        let metadata = match file.metadata() {
            Ok(metadata) => metadata,
            Err(_) => {
                self.is_complete = false;
                return 0;
            }
        };
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            self.is_complete = false;
            return 0;
        }
        let mut identity = BY_HANDLE_FILE_INFORMATION::default();
        let mut standard = FILE_STANDARD_INFO::default();
        // SAFETY: the handle is live and both outputs have their complete declared size.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut identity) } == 0
            || unsafe {
                GetFileInformationByHandleEx(
                    file.as_raw_handle(),
                    FileStandardInfo,
                    (&mut standard as *mut FILE_STANDARD_INFO).cast(),
                    size_of::<FILE_STANDARD_INFO>() as u32,
                )
            } == 0
        {
            self.is_complete = false;
            return 0;
        }
        if volume.is_some_and(|volume| volume != identity.dwVolumeSerialNumber) {
            return 0;
        }
        let id = (
            identity.dwVolumeSerialNumber,
            (u64::from(identity.nFileIndexHigh) << 32) | u64::from(identity.nFileIndexLow),
        );
        if !self.linked.insert(id) {
            return 0;
        }
        let mut total = u64::try_from(standard.AllocationSize).unwrap_or_default();
        if metadata.is_dir() {
            match std::fs::read_dir(path) {
                Ok(entries) => {
                    for entry in entries {
                        match entry {
                            Ok(entry) => {
                                total = total.saturating_add(self.walk(
                                    &entry.path(),
                                    Some(identity.dwVolumeSerialNumber),
                                    depth + 1,
                                ))
                            }
                            Err(_) => self.is_complete = false,
                        }
                    }
                }
                Err(_) => self.is_complete = false,
            }
        }
        total
    }
}
pub fn private_size(_path: &Path) -> io::Result<Option<u64>> {
    Ok(None)
}
