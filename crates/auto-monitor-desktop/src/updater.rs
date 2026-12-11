use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{path::PathBuf, process::Command, time::Duration};

const RELEASES: &str = "https://api.github.com/repos/sdnlink/the_last_km/releases/latest";
const MAX_SIZE: u64 = 512 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
}
#[derive(Serialize)]
pub struct Update {
    version: String,
    tag: String,
    asset: String,
}

fn newer(version: &str) -> bool {
    let parts = |s: &str| -> Option<Vec<u64>> {
        let items: Vec<_> = s.split('.').collect();
        if items.len() != 3 {
            return None;
        }
        items
            .into_iter()
            .map(str::parse)
            .collect::<Result<Vec<u64>, _>>()
            .ok()
    };
    matches!((parts(version), parts(env!("CARGO_PKG_VERSION"))), (Some(a), Some(b)) if a > b)
}

fn asset_name(version: &str) -> Result<String, String> {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => return Err(format!("不支持的处理器：{other}")),
    };
    let (platform, extension) = match std::env::consts::OS {
        "windows" => ("windows", "-setup.exe"),
        "macos" => ("macos", ".dmg"),
        "linux" => {
            let os = std::fs::read_to_string("/etc/os-release")
                .unwrap_or_default()
                .to_lowercase();
            if os.lines().any(|line| {
                line.starts_with("id=")
                    && ["fedora", "rhel", "centos", "opensuse", "sles"]
                        .iter()
                        .any(|name| line.contains(name))
            }) || os.lines().any(|line| {
                line.starts_with("id_like=")
                    && ["fedora", "rhel", "suse"]
                        .iter()
                        .any(|name| line.contains(name))
            }) {
                ("linux", ".rpm")
            } else {
                ("linux", ".deb")
            }
        }
        other => return Err(format!("不支持的系统：{other}")),
    };
    Ok(format!(
        "AutoMonitor-{version}-{platform}-{arch}{extension}"
    ))
}

fn client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(180))
        .user_agent("AutoMonitor-Updater")
        .build()
        .map_err(|e| e.to_string())
}

async fn latest(client: &Client) -> Result<Option<(Update, Release)>, String> {
    let release: Release = client
        .get(RELEASES)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let version = release
        .tag_name
        .strip_prefix("desktop-v")
        .or_else(|| release.tag_name.strip_prefix('v'))
        .ok_or("Release 标签格式不正确")?;
    if !newer(version) {
        return Ok(None);
    }
    let update = Update {
        version: version.to_owned(),
        tag: release.tag_name.clone(),
        asset: asset_name(version)?,
    };
    if !release.assets.iter().any(|a| a.name == update.asset) {
        return Err("新版缺少当前平台的安装包".into());
    }
    Ok(Some((update, release)))
}

fn verified_asset<'a>(release: &'a Release, name: &str) -> Result<&'a Asset, String> {
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == name)
        .ok_or("升级文件不存在")?;
    if asset.size == 0 || asset.size > MAX_SIZE {
        return Err("升级文件大小异常".into());
    }
    let url = Url::parse(&asset.browser_download_url).map_err(|e| e.to_string())?;
    if url.scheme() != "https"
        || url.host_str() != Some("github.com")
        || !url.path().starts_with(&format!(
            "/sdnlink/the_last_km/releases/download/{}/",
            release.tag_name
        ))
        || url.path_segments().and_then(Iterator::last) != Some(name)
    {
        return Err("升级文件地址不可信".into());
    }
    Ok(asset)
}

async fn fetch(client: &Client, asset: &Asset) -> Result<Vec<u8>, String> {
    let bytes = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .bytes()
        .await
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 != asset.size || bytes.len() as u64 > MAX_SIZE {
        return Err("升级文件下载不完整".into());
    }
    Ok(bytes.to_vec())
}

#[tauri::command]
pub async fn check_update() -> Result<Option<Update>, String> {
    latest(&client()?)
        .await
        .map(|result| result.map(|(update, _)| update))
}

#[tauri::command]
pub async fn install_update(tag: String) -> Result<String, String> {
    let client = client()?;
    let (update, release) = latest(&client).await?.ok_or("当前已是最新版本")?;
    if update.tag != tag {
        return Err("新版已变更，请重新检查更新".into());
    }
    let asset = verified_asset(&release, &update.asset)?;
    let sums = verified_asset(&release, "SHA256SUMS")?;
    let sum_text = String::from_utf8(fetch(&client, sums).await?).map_err(|e| e.to_string())?;
    let expected = sum_text
        .lines()
        .find_map(|line| {
            let (hash, name) = line.split_once("  ")?;
            (name == update.asset
                && hash.len() == 64
                && hash.bytes().all(|c| c.is_ascii_hexdigit()))
            .then_some(hash)
        })
        .ok_or("校验清单缺少安装包")?;
    let bytes = fetch(&client, asset).await?;
    if Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        != expected.to_lowercase()
    {
        return Err("安装包 SHA256 校验失败".into());
    }
    let folder: PathBuf = std::env::temp_dir().join(format!(
        "auto-monitor-update-{}-{}",
        update.version,
        std::process::id()
    ));
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let file = folder.join(&update.asset);
    std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
    let mut command = if cfg!(target_os = "windows") {
        Command::new(&file)
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(&file);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(&file);
        c
    };
    command
        .spawn()
        .map_err(|e| format!("无法启动安装程序：{e}，安装包位于 {}", file.display()))?;
    Ok(if cfg!(target_os = "macos") {
        format!(
            "已打开安装包：{}。请将 Auto Monitor 拖入应用程序并重新打开。",
            file.display()
        )
    } else {
        format!(
            "已打开安装程序：{}。请关闭 Auto Monitor 后按安装向导完成升级。",
            file.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compares_versions_numerically() {
        assert!(newer("99.10.1"));
        assert!(!newer(env!("CARGO_PKG_VERSION")));
        assert!(!newer("untrusted"));
    }
}
