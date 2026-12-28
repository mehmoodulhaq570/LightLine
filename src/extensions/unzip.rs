//! Unpacking a zip on Linux and macOS. Windows has a `tar` that does it;
//! Linux may have no program for it at all.

use flate2::Crc;
use flate2::read::DeflateDecoder;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path};

/// Far more than any tool LightLine downloads.
const MAX_UNPACKED: u64 = 2 * 1024 * 1024 * 1024;

const DAMAGED: &str = "the zip is damaged";

fn number<const N: usize>(bytes: &[u8], at: usize) -> Result<u64, String> {
    let bytes = at.checked_add(N).and_then(|end| bytes.get(at..end));
    let bytes = bytes.ok_or(DAMAGED)?;
    Ok(bytes
        .iter()
        .rev()
        .fold(0, |number, &byte| (number << 8) | u64::from(byte)))
}

/// Unpacks `zip` into the folder `into`. Files keep whether they may be
/// run. One that would land outside, or is a link, stops it.
pub(super) fn unzip(zip: &[u8], into: &Path) -> Result<(), String> {
    // The list of files is at the end, before a comment of up to 64 KB.
    let last = zip.len().checked_sub(22).ok_or(DAMAGED)?;
    let end = (last.saturating_sub(0xffff)..=last)
        .rev()
        .find(|&at| zip[at..].starts_with(b"PK\x05\x06"))
        .ok_or("it isn't a zip")?;
    let files = number::<2>(zip, end + 10)?;
    let mut entry = number::<4>(zip, end + 16)? as usize;
    if files == 0xffff || entry == 0xffff_ffff {
        return Err("the zip is too big".into());
    }
    let mut unpacked = 0;
    for _ in 0..files {
        if number::<4>(zip, entry)? != 0x0201_4b50 {
            return Err(DAMAGED.into());
        }
        let made_on_unix = number::<1>(zip, entry + 5)? == 3;
        let encrypted = number::<2>(zip, entry + 8)? & 1 != 0;
        let method = number::<2>(zip, entry + 10)?;
        let check = number::<4>(zip, entry + 16)? as u32;
        let packed = number::<4>(zip, entry + 20)? as usize;
        let size = number::<4>(zip, entry + 24)?;
        let name_length = number::<2>(zip, entry + 28)? as usize;
        let rest = number::<2>(zip, entry + 30)? + number::<2>(zip, entry + 32)?;
        let mode = (number::<4>(zip, entry + 38)? >> 16) as u32;
        let local = number::<4>(zip, entry + 42)? as usize;
        let name = zip.get(entry + 46..entry + 46 + name_length);
        let name = std::str::from_utf8(name.ok_or(DAMAGED)?).map_err(|_| DAMAGED)?;
        entry += 46 + name_length + rest as usize;

        let mut parts = Path::new(name).components();
        let inside = parts.all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
        let link = made_on_unix && mode & 0o170_000 == 0o120_000;
        if !inside || link || encrypted {
            return Err(format!("the zip has an entry that isn't allowed: {name}"));
        }
        let path = into.join(name);
        if name.ends_with('/') {
            std::fs::create_dir_all(&path).map_err(|error| error.to_string())?;
            continue;
        }
        unpacked += size;
        if unpacked > MAX_UNPACKED {
            return Err("the zip is too big".into());
        }
        // The file's own header repeats its name, and may add more to it.
        if number::<4>(zip, local)? != 0x0403_4b50 {
            return Err(DAMAGED.into());
        }
        let start = local
            + 30
            + number::<2>(zip, local + 26)? as usize
            + number::<2>(zip, local + 28)? as usize;
        let data = zip.get(start..start + packed).ok_or(DAMAGED)?;
        let mut content = Vec::new();
        match method {
            0 => content.extend_from_slice(data),
            8 => {
                DeflateDecoder::new(data)
                    .take(size + 1)
                    .read_to_end(&mut content)
                    .map_err(|_| DAMAGED)?;
            }
            _ => return Err(format!("{name} is packed in an unknown way")),
        }
        let mut sum = Crc::new();
        sum.update(&content);
        if content.len() as u64 != size || sum.sum() != check {
            return Err(DAMAGED.into());
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        }
        std::fs::write(&path, &content).map_err(|error| error.to_string())?;
        if made_on_unix && mode & 0o111 != 0 {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::io::Write;

    /// A zip of `files`: name, Unix mode, content. Every other one is
    /// stored as it is.
    pub(crate) fn zip_of(files: &[(&str, u32, &[u8])]) -> Vec<u8> {
        let (mut zip, mut list) = (Vec::new(), Vec::new());
        for (index, (name, mode, content)) in files.iter().enumerate() {
            let mut sum = Crc::new();
            sum.update(content);
            let method = if index % 2 == 0 { 8u16 } else { 0 };
            let data = if method == 8 {
                let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
                encoder.write_all(content).unwrap();
                encoder.finish().unwrap()
            } else {
                content.to_vec()
            };
            let local = zip.len() as u32;
            // From "flags" to "extra length", the same in both headers.
            let mut common = Vec::new();
            common.extend(0u16.to_le_bytes());
            common.extend(method.to_le_bytes());
            common.extend([0; 4]);
            common.extend(sum.sum().to_le_bytes());
            common.extend((data.len() as u32).to_le_bytes());
            common.extend((content.len() as u32).to_le_bytes());
            common.extend((name.len() as u16).to_le_bytes());
            common.extend(0u16.to_le_bytes());
            zip.extend(b"PK\x03\x04\x14\x00");
            zip.extend(&common);
            zip.extend(name.as_bytes());
            zip.extend(&data);
            list.extend(b"PK\x01\x02\x14\x03\x14\x00");
            list.extend(&common);
            list.extend([0; 6]);
            list.extend((mode << 16).to_le_bytes());
            list.extend(local.to_le_bytes());
            list.extend(name.as_bytes());
        }
        let (start, count) = (zip.len() as u32, files.len() as u16);
        zip.extend(&list);
        zip.extend(b"PK\x05\x06\0\0\0\0");
        zip.extend(count.to_le_bytes());
        zip.extend(count.to_le_bytes());
        zip.extend((list.len() as u32).to_le_bytes());
        zip.extend(start.to_le_bytes());
        zip.extend([0; 2]);
        zip
    }

    #[test]
    fn a_zip_is_unpacked_with_what_may_be_run() {
        let into = std::env::temp_dir().join(format!("lightline-unzip-{}", std::process::id()));
        std::fs::create_dir_all(&into).unwrap();
        let long = b"text ".repeat(10_000);
        let zip = zip_of(&[
            ("bin/", 0o040_755, b""),
            ("bin/tool", 0o100_755, b"program"),
            ("notes/long.txt", 0o100_644, &long),
        ]);
        unzip(&zip, &into).unwrap();
        assert_eq!(std::fs::read(into.join("bin/tool")).unwrap(), b"program");
        assert_eq!(std::fs::read(into.join("notes/long.txt")).unwrap(), long);
        let runs = |name: &str| {
            let mode = std::fs::metadata(into.join(name)).unwrap().permissions();
            mode.mode() & 0o111 != 0
        };
        assert!(runs("bin/tool") && !runs("notes/long.txt"));

        for name in ["../out", "/etc/out", "a/../../out"] {
            assert!(unzip(&zip_of(&[(name, 0o100_644, b"x")]), &into).is_err());
        }
        let link = zip_of(&[("link", 0o120_777, b"/etc")]);
        assert!(unzip(&link, &into).is_err());
        assert!(!into.parent().unwrap().join("out").exists());
        // Changed or cut short, wherever it is.
        let mut changed = zip.clone();
        let at = changed.windows(7).position(|w| w == b"program").unwrap();
        changed[at] = b'P';
        assert!(unzip(&changed, &into).is_err());
        for length in 0..zip.len() {
            assert!(unzip(&zip[..length], &into).is_err(), "{length}");
        }
        std::fs::remove_dir_all(&into).unwrap();
    }
}
