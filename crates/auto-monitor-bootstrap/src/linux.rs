//! Native self-extracting entry point for a local, private Linux GUI runtime.
//! Only tar/gzip are needed for the first extraction. No Python or container.
use std::{
    env, fs,
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};

const MAGIC: &[u8] = b"AUTO_MONITOR_NATIVE_V1";

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn replace_binary(data: &mut [u8], old: &[u8], new: &[u8]) -> io::Result<()> {
    let mut position = 0;
    while let Some(relative) = data[position..]
        .windows(old.len())
        .position(|part| part == old)
    {
        let found = position + relative;
        let start = data[..found]
            .iter()
            .rposition(|byte| *byte == 0)
            .map_or(0, |index| index + 1);
        let end = found
            + data[found..]
                .iter()
                .position(|byte| *byte == 0)
                .ok_or_else(|| invalid("unterminated runtime prefix"))?;
        let mut padded_end = end;
        while padded_end < data.len() && data[padded_end] == 0 {
            padded_end += 1;
        }
        let replacement = replace_bytes(&data[start..end], old, new);
        if replacement.len() >= padded_end - start {
            return Err(invalid(
                "application cache path exceeds runtime prefix capacity",
            ));
        }
        data[start..padded_end].fill(0);
        data[start..start + replacement.len()].copy_from_slice(&replacement);
        position = padded_end;
    }
    Ok(())
}

fn replace_bytes(data: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
    let mut output = Vec::new();
    let mut position = 0;
    while let Some(relative) = data[position..]
        .windows(old.len())
        .position(|part| part == old)
    {
        let found = position + relative;
        output.extend_from_slice(&data[position..found]);
        output.extend_from_slice(new);
        position = found + old.len();
    }
    output.extend_from_slice(&data[position..]);
    output
}

fn relocate(directory: &Path, final_directory: &Path) -> io::Result<()> {
    let manifest = fs::read_to_string(directory.join(".runtime-relocation"))?;
    let mut lines = manifest.lines();
    let original = lines
        .next()
        .filter(|line| !line.is_empty())
        .ok_or_else(|| invalid("missing original runtime prefix"))?;
    let destination = final_directory.join("runtime");
    let destination = destination
        .to_str()
        .ok_or_else(|| invalid("cache path must be valid UTF-8"))?;
    for line in lines {
        let (mode, relative) = line
            .split_once(' ')
            .ok_or_else(|| invalid("invalid relocation entry"))?;
        let relative = Path::new(relative);
        if relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(invalid("invalid runtime asset path"));
        }
        let path = directory.join(relative);
        if fs::symlink_metadata(&path)?.file_type().is_symlink() {
            return Err(invalid("relocation cannot follow symlinks"));
        }
        let mut data = fs::read(&path)?;
        match mode {
            "B" => replace_binary(&mut data, original.as_bytes(), destination.as_bytes())?,
            "T" => data = replace_bytes(&data, original.as_bytes(), destination.as_bytes()),
            _ => return Err(invalid("unknown relocation mode")),
        }
        let permissions = fs::metadata(&path)?.permissions();
        // Private extraction is not visible until all files are relocated.
        fs::write(&path, data)?;
        fs::set_permissions(&path, permissions)?;
    }
    Ok(())
}

fn extract(
    mut file: fs::File,
    offset: u64,
    length: u64,
    staging: &Path,
    final_directory: &Path,
) -> io::Result<()> {
    fs::create_dir(staging)?;
    fs::set_permissions(staging, fs::Permissions::from_mode(0o700))?;
    let result = (|| {
        let mut child = Command::new("tar")
            .env_remove("TAR_OPTIONS")
            .env_remove("GZIP")
            .args(["-xzf", "-", "-C"])
            .arg(staging)
            .stdin(Stdio::piped())
            .spawn()?;
        file.seek(SeekFrom::Start(offset))?;
        let mut input = child
            .stdin
            .take()
            .ok_or_else(|| invalid("missing extractor input"))?;
        let copied = io::copy(&mut file.take(length), &mut input);
        drop(input);
        let status = child.wait()?;
        if copied? != length || !status.success() {
            return Err(invalid("native runtime extraction failed"));
        }
        relocate(staging, final_directory)?;
        fs::write(staging.join(".complete"), b"native-runtime-v1\n")?;
        match fs::rename(staging, final_directory) {
            Ok(()) => Ok(()),
            Err(_) if final_directory.join(".complete").is_file() => Ok(()),
            Err(error) => Err(error),
        }
    })();
    if staging.exists() {
        let _ = fs::remove_dir_all(staging);
    }
    result
}

fn run() -> io::Result<()> {
    let executable = env::current_exe()?;
    let mut file = fs::File::open(&executable)?;
    let size = file.metadata()?.len();
    let footer_size = MAGIC.len() + 8 + 64;
    if size < footer_size as u64 {
        return Err(invalid("native distribution has no payload"));
    }
    file.seek(SeekFrom::End(-(footer_size as i64)))?;
    let mut footer = vec![0; footer_size];
    file.read_exact(&mut footer)?;
    if &footer[..MAGIC.len()] != MAGIC {
        return Err(invalid("native distribution footer is invalid"));
    }
    let length = u64::from_le_bytes(footer[MAGIC.len()..MAGIC.len() + 8].try_into().unwrap());
    let offset = size
        .checked_sub(footer_size as u64)
        .and_then(|value| value.checked_sub(length))
        .ok_or_else(|| invalid("native payload size is invalid"))?;
    let digest = std::str::from_utf8(&footer[MAGIC.len() + 8..])
        .map_err(|_| invalid("invalid payload identifier"))?;
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(invalid("invalid payload identifier"));
    }
    let cache = env::var_os("XDG_CACHE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .ok_or_else(|| invalid("cannot determine native application cache directory"))?;
    let base = cache.join("auto-monitor/native");
    fs::create_dir_all(&base)?;
    if fs::symlink_metadata(&base)?.file_type().is_symlink() {
        return Err(invalid("native application cache must not be a symlink"));
    }
    fs::set_permissions(&base, fs::Permissions::from_mode(0o700))?;
    let directory = base.join(digest);
    if !directory.join(".complete").is_file() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| invalid("system clock precedes the Unix epoch"))?
            .as_nanos();
        let staging = base.join(format!(".{digest}-{}-{nonce}", std::process::id()));
        extract(file, offset, length, &staging, &directory)?;
    }
    let error = Command::new(directory.join("auto-monitor-desktop"))
        .env("AUTO_MONITOR_LAUNCHER", &executable)
        .args(env::args_os().skip(1))
        .exec();
    Err(error)
}

pub fn main() {
    if let Err(error) = run() {
        let _ = writeln!(io::stderr(), "Auto Monitor: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relocation_preserves_elf_offsets_and_multiple_paths() {
        let mut data = b"\x7fELF\0/old/lib:/old/data\0\0\0\0\0\0\0\0\0\0TAIL".to_vec();
        let length = data.len();
        replace_binary(&mut data, b"/old", b"/newer").unwrap();
        assert_eq!(data.len(), length);
        let expected = b"/newer/lib:/newer/data\0";
        assert!(data.windows(expected.len()).any(|part| part == expected));
        assert_eq!(&data[length - 4..], b"TAIL");
    }

    #[test]
    fn relocation_rejects_a_path_that_would_overwrite_an_adjacent_symbol() {
        let mut data = b"/old/lib\0SYMBOL".to_vec();
        assert!(replace_binary(&mut data, b"/old", b"/too-long").is_err());
        assert_eq!(data, b"/old/lib\0SYMBOL");
    }
}
