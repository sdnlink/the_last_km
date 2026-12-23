// AM-CONTRACT WINDOW_READ: 窗口尺寸持久化。输入沿签名，保留普通逻辑尺寸与最大化状态，关闭和退出原子保存，损坏回默认并报告错误，不影响任务生命周期。验收WINDOW1、WINDOW2
// AM-CONTRACT WINDOW_UPDATE: 窗口尺寸持久化。输入沿签名，保留普通逻辑尺寸与最大化状态，关闭和退出原子保存，损坏回默认并报告错误，不影响任务生命周期。验收WINDOW1、WINDOW2
// AM-CONTRACT WINDOW_SAVE: 窗口尺寸持久化。输入沿签名，保留普通逻辑尺寸与最大化状态，关闭和退出原子保存，损坏回默认并报告错误，不影响任务生命周期。验收WINDOW1、WINDOW2
use serde::{Deserialize, Serialize};
use std::path::Path;
use tauri::WebviewWindow;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct WindowState {
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
}

impl WindowState {
    pub fn load(path: &Path) -> Self {
        let fallback = Self {
            width: 1040.0,
            height: 720.0,
            maximized: false,
        };
        match std::fs::read(path) {
            Ok(bytes) => match serde_json::from_slice::<Self>(&bytes) {
                Ok(state)
                    if state.width.is_finite()
                        && state.height.is_finite()
                        && state.width > 0.0
                        && state.height > 0.0 =>
                {
                    state
                }
                _ => {
                    eprintln!("窗口状态无效，使用默认尺寸：{}", path.display());
                    fallback
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => fallback,
            Err(error) => {
                eprintln!("无法读取窗口状态 {}：{error}", path.display());
                fallback
            }
        }
    }

    pub fn capture(&mut self, window: &WebviewWindow) -> tauri::Result<()> {
        if window.is_minimized()? {
            return Ok(());
        }
        self.maximized = window.is_maximized()?;
        if !self.maximized {
            let size = window
                .inner_size()?
                .to_logical::<f64>(window.scale_factor()?);
            if size.width > 0.0 && size.height > 0.0 {
                self.width = size.width;
                self.height = size.height;
            }
        }
        Ok(())
    }

    pub fn save(&self, path: &Path) {
        if let Err(error) = auto_monitor_core::storage::save_json(path, self) {
            eprintln!("无法保存窗口状态 {}：{error}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_saved_geometry_and_handles_invalid_files() {
        let root =
            std::env::temp_dir().join(format!("auto-monitor-window-state-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("window-state.json");
        assert_eq!(WindowState::load(&path).width, 1040.0);
        let saved = WindowState {
            width: 1170.0,
            height: 810.0,
            maximized: true,
        };
        saved.save(&path);
        let restored = WindowState::load(&path);
        assert_eq!(
            (restored.width, restored.height, restored.maximized),
            (1170.0, 810.0, true)
        );
        for invalid in ["invalid", r#"{"width":0,"height":810,"maximized":false}"#] {
            std::fs::write(&path, invalid).unwrap();
            assert_eq!(WindowState::load(&path).height, 720.0);
        }
        assert_eq!(WindowState::load(&root).width, 1040.0);
        saved.save(&root.join("absent/window-state.json"));
        assert!(!root.join("absent").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
