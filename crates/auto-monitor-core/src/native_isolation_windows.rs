//! Existing-path write protection without changing ACLs or persistent attributes.
//! This is not a filesystem sandbox: creation and paths outside the roots remain unrestricted.
use super::{canonical, protected_roots, IsolationGuard};
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs::{self, OpenOptions},
    io::Read,
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const FILE_SHARE_READ: u32 = 1;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const MAX_ENTRIES: usize = 65_536;

pub(super) fn same_component(left: &OsStr, right: &OsStr) -> bool {
    use windows_sys::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};
    let left: Vec<u16> = left.encode_wide().collect();
    let right: Vec<u16> = right.encode_wide().collect();
    let (Ok(left_len), Ok(right_len)) = (i32::try_from(left.len()), i32::try_from(right.len()))
    else {
        return false;
    };
    unsafe {
        CompareStringOrdinal(left.as_ptr(), left_len, right.as_ptr(), right_len, 1) == CSTR_EQUAL
    }
}

pub(super) fn protect(
    workspace: &Path,
    read_only: bool,
    paths: &[String],
) -> Result<IsolationGuard, String> {
    let workspace = canonical(workspace)?;
    let mut roots = protected_roots(&workspace, paths)?;
    git_metadata_roots(&workspace, &mut roots)?;
    if read_only {
        roots.insert(workspace);
    }
    lock_roots(roots)
}

fn read_pointer(path: &Path) -> Result<String, String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(8193).read_to_end(&mut bytes))
        .map_err(|error| format!("无法读取 Git 元数据路径 {}：{error}", path.display()))?;
    if bytes.len() > 8192 {
        return Err(format!("Git 元数据路径文件过大：{}", path.display()));
    }
    String::from_utf8(bytes).map_err(|_| format!("Git 元数据路径不是 UTF-8：{}", path.display()))
}

fn git_metadata_roots(workspace: &Path, roots: &mut BTreeSet<PathBuf>) -> Result<(), String> {
    let marker = workspace.join(".git");
    if marker.is_file() {
        let text = read_pointer(&marker)?;
        let value = text
            .strip_prefix("gitdir:")
            .ok_or_else(|| format!("Git worktree 入口无效：{}", marker.display()))?;
        let directory = canonical(&workspace.join(value.trim()))?;
        // Shared repository metadata belongs to other worktrees too. Global
        // share locks there would block independent tasks' accepted commits.
        // Only retain the current worktree's private metadata here.
        roots.insert(directory);
    }
    Ok(())
}

fn lock_roots(roots: BTreeSet<PathBuf>) -> Result<IsolationGuard, String> {
    let mut guard = IsolationGuard::default();
    let retry_until = Instant::now() + Duration::from_millis(750);
    let mut pending: Vec<_> = roots.into_iter().collect();
    let mut visited = BTreeSet::new();
    while let Some(path) = pending.pop() {
        if !visited.insert(path.clone()) {
            continue;
        }
        if guard.handles.len() >= MAX_ENTRIES {
            return Err(format!("Windows 文件保护超过 {MAX_ENTRIES} 个条目，尚未启动角色；请精简工作副本中的临时产物后继续"));
        }
        let handle = loop {
            match OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&path)
            {
                Ok(handle) => break handle,
                Err(error) if matches!(error.raw_os_error(), Some(32 | 33)) && Instant::now() < retry_until => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(format!("无法建立 Windows 文件写保护 {}：{error}；请关闭正在写入或删除该路径的程序后继续", path.display())),
            }
        };
        let metadata = handle.metadata().map_err(|error| error.to_string())?;
        guard.handles.push(handle);
        // Lock link entries, but do not walk junctions into unrelated projects,
        // loop back into this tree, or traverse cloud reparse providers.
        if metadata.is_dir() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
            for entry in fs::read_dir(&path).map_err(|error| error.to_string())? {
                if pending.len() + guard.handles.len() >= MAX_ENTRIES {
                    return Err(format!("Windows 文件保护超过 {MAX_ENTRIES} 个条目，尚未启动角色；请精简工作副本中的临时产物后继续"));
                }
                pending.push(entry.map_err(|error| error.to_string())?.path());
            }
        }
    }
    Ok(guard)
}
