//! Benchmark data: a big incompressible file and a folder of many mixed-size files,
//! generated deterministically; manifests to check copies byte for byte.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use sha2::{Digest, Sha256};

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn fill(&mut self, buffer: &mut [u8]) {
        for chunk in buffer.chunks_mut(8) {
            let value = self.next().to_le_bytes();
            chunk.copy_from_slice(&value[..chunk.len()]);
        }
    }
}

pub fn write_random(path: &Path, size: u64, seed: u64) -> std::io::Result<()> {
    let mut rng = Rng::new(seed);
    let mut file = std::io::BufWriter::with_capacity(4 << 20, std::fs::File::create(path)?);
    let mut buffer = vec![0u8; 1 << 20];
    let mut left = size;
    while left > 0 {
        let count = left.min(buffer.len() as u64) as usize;
        rng.fill(&mut buffer[..count]);
        file.write_all(&buffer[..count])?;
        left -= count as u64;
    }
    file.flush()
}

/// 5,000 files in 150 folders, about 200 MiB: mostly small, some medium, a few large.
pub fn write_tree(root: &Path, files: usize, seed: u64) -> std::io::Result<u64> {
    let mut rng = Rng::new(seed);
    let mut total = 0;
    for index in 0..files {
        let folder = root.join(format!("dir{:02}/sub{}", index % 50, index % 3));
        std::fs::create_dir_all(&folder)?;
        let roll = rng.next() % 1000;
        let size = match roll {
            0..=899 => 512 + rng.next() % (16 * 1024),
            900..=989 => 32 * 1024 + rng.next() % (224 * 1024),
            _ => 1024 * 1024 + rng.next() % (2 * 1024 * 1024),
        };
        write_random(
            &folder.join(format!("file{index:05}.bin")),
            size,
            seed ^ index as u64,
        )?;
        total += size;
    }
    Ok(total)
}

/// Rewrites every hundredth file with new content (1%).
pub fn change_one_percent(root: &Path, seed: u64) -> std::io::Result<usize> {
    let mut changed = 0;
    for (index, path) in files(root)?.into_iter().enumerate() {
        if index % 100 == 0 {
            let size = std::fs::metadata(root.join(&path))?.len();
            write_random(&root.join(&path), size + 7, seed ^ index as u64 ^ 0xABCD)?;
            changed += 1;
        }
    }
    Ok(changed)
}

pub fn files(root: &Path) -> std::io::Result<Vec<String>> {
    let mut found = Vec::new();
    let mut pending = vec![String::new()];
    while let Some(relative) = pending.pop() {
        for item in std::fs::read_dir(root.join(&relative))? {
            let item = item?;
            let name = item.file_name().into_string().unwrap_or_default();
            let path = if relative.is_empty() {
                name
            } else {
                format!("{relative}/{name}")
            };
            if item.file_type()?.is_dir() {
                pending.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Path → (size, SHA-256) for every file under `root`.
pub fn manifest(root: &Path) -> std::io::Result<BTreeMap<String, (u64, String)>> {
    let mut manifest = BTreeMap::new();
    for path in files(root)? {
        let data = std::fs::read(root.join(&path))?;
        manifest.insert(path, (data.len() as u64, hex(&Sha256::digest(&data))));
    }
    Ok(manifest)
}

pub fn file_hash(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut hasher = Sha256::new();
    let mut file = std::fs::File::open(path)?;
    let mut buffer = vec![0u8; 4 << 20];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(hex(&hasher.finalize()));
        }
        hasher.update(&buffer[..read]);
    }
}

/// Copies a tree, keeping modification times (so a sync sees the copies as unchanged).
pub fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    for path in files(from)? {
        let target = to.join(&path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(from.join(&path), &target)?;
        let modified = std::fs::metadata(from.join(&path))?.modified()?;
        std::fs::File::options()
            .write(true)
            .open(&target)?
            .set_modified(modified)?;
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
