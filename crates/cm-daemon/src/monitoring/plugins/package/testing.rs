//! Writes small zips for tests: stored entries unless asked otherwise, a Unix host, the given
//! modes.

/// One entry: its name, contents and Unix mode (file type included).
pub(crate) struct Entry {
    pub(crate) name: String,
    pub(crate) data: Vec<u8>,
    pub(crate) mode: u32,
    /// Deflated, as one stored deflate block, instead of stored.
    pub(crate) deflated: bool,
    /// Zeros for the CRC and sizes in the local header, which a data descriptor after the data
    /// gives instead, as streaming zip tools write them.
    pub(crate) descriptor: bool,
    /// Bytes before the local header that belong to no entry.
    pub(crate) padding: Vec<u8>,
}

impl Entry {
    pub(crate) fn file(name: &str, data: &str) -> Self {
        Self::bytes(name, data.as_bytes())
    }

    pub(crate) fn bytes(name: &str, data: &[u8]) -> Self {
        Self {
            name: name.to_owned(),
            data: data.to_vec(),
            mode: 0o100_644,
            deflated: false,
            descriptor: false,
            padding: Vec::new(),
        }
    }

    /// A file as Finder's Compress and `ditto` write one: deflated, with a data descriptor.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn streamed(name: &str, data: &[u8]) -> Self {
        Self {
            deflated: true,
            descriptor: true,
            ..Self::bytes(name, data)
        }
    }

    // The fake server only builds plain packages.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn folder(name: &str) -> Self {
        Self {
            mode: 0o040_755,
            ..Self::bytes(name, b"")
        }
    }

    // The fake server only builds plain packages.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn link(name: &str, target: &str) -> Self {
        Self {
            mode: 0o120_777,
            ..Self::file(name, target)
        }
    }
}

/// A zip holding `entries`, in order.
pub(crate) fn zip(entries: &[Entry]) -> Vec<u8> {
    zip_with_gap(entries, &[])
}

/// A zip holding `entries`, in order, and then `gap`, which belongs to no entry.
pub(crate) fn zip_with_gap(entries: &[Entry], gap: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        out.extend_from_slice(&entry.padding);
        let offset = u32::try_from(out.len()).expect("test zips are small");
        let name = entry.name.as_bytes();
        let data = if entry.deflated {
            stored_block(&entry.data)
        } else {
            entry.data.clone()
        };
        let size = u32::try_from(entry.data.len()).expect("test zips are small");
        let packed = u32::try_from(data.len()).expect("test zips are small");
        let name_length = u16::try_from(name.len()).expect("test names are short");
        let crc = crc32(&entry.data);
        let flags: u16 = if entry.descriptor { 1 << 3 } else { 0 };
        let method: u16 = if entry.deflated { 8 } else { 0 };
        let mut fields = Vec::new();
        fields.extend_from_slice(&flags.to_le_bytes());
        fields.extend_from_slice(&method.to_le_bytes());
        fields.extend_from_slice(&[0; 4]);
        let mut sums = Vec::new();
        sums.extend_from_slice(&crc.to_le_bytes());
        sums.extend_from_slice(&packed.to_le_bytes());
        sums.extend_from_slice(&size.to_le_bytes());

        out.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        out.extend_from_slice(&20_u16.to_le_bytes());
        out.extend_from_slice(&fields);
        if entry.descriptor {
            out.extend_from_slice(&[0; 12]);
        } else {
            out.extend_from_slice(&sums);
        }
        out.extend_from_slice(&name_length.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(&data);
        if entry.descriptor {
            out.extend_from_slice(&0x0807_4b50_u32.to_le_bytes());
            out.extend_from_slice(&sums);
        }

        central.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        central.extend_from_slice(&0x031e_u16.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&fields);
        central.extend_from_slice(&sums);
        central.extend_from_slice(&name_length.to_le_bytes());
        central.extend_from_slice(&[0; 8]);
        central.extend_from_slice(&(entry.mode << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    out.extend_from_slice(gap);
    let directory = u32::try_from(out.len()).expect("test zips are small");
    let count = u16::try_from(entries.len()).expect("test zips are small");
    let size = u32::try_from(central.len()).expect("test zips are small");
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&directory.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out
}

/// A package that installs and does nothing else.
pub(crate) fn minimal(install: &str) -> Vec<u8> {
    zip(&[Entry::file("install.sh", install)])
}

/// `data` as a deflate stream of one stored block, which any inflater reads.
fn stored_block(data: &[u8]) -> Vec<u8> {
    let length = u16::try_from(data.len()).expect("one block");
    let mut out = vec![1];
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&(!length).to_le_bytes());
    out.extend_from_slice(data);
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}
