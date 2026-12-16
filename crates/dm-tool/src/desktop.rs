//! Per-user application menu entry for installs without package data files.
use clap::Subcommand;
use std::{path::Path, process::Command};

const APP_ID: &str = "damiao-motor-debug-tool";
const ICON: &[u8] = include_bytes!("../assets/icon.png");
const ENTRY: &str = include_str!("../assets/damiao-motor-debug-tool.desktop");

#[derive(Subcommand)]
pub enum Action {
    /// Add the graphical tool to the application menu.
    Install,
    /// Remove the graphical tool from the application menu.
    Uninstall,
}

pub fn run(action: &Action) -> Result<(), String> {
    let file = format!("{APP_ID}.desktop");
    let icon = ["--novendor", "--mode", "user", "--size", "256"];
    let menu = ["--novendor", "--mode", "user"];
    match action {
        Action::Install => {
            let executable = std::env::current_exe().map_err(|e| e.to_string())?;
            let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
            let (entry, image) = (dir.path().join(&file), dir.path().join("icon.png"));
            std::fs::write(&entry, entry_for(&executable)?).map_err(|e| e.to_string())?;
            std::fs::write(&image, ICON).map_err(|e| e.to_string())?;
            xdg(Command::new("xdg-icon-resource")
                .arg("install")
                .args(icon)
                .arg(&image)
                .arg(APP_ID))?;
            xdg(Command::new("xdg-desktop-menu")
                .arg("install")
                .args(menu)
                .arg(&entry))
        }
        Action::Uninstall => {
            xdg(Command::new("xdg-desktop-menu")
                .arg("uninstall")
                .args(menu)
                .arg(&file))?;
            xdg(Command::new("xdg-icon-resource")
                .arg("uninstall")
                .args(&icon[1..])
                .arg(APP_ID))
        }
    }
}

fn xdg(command: &mut Command) -> Result<(), String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let status = command
        .status()
        .map_err(|e| format!("{name} from xdg-utils could not start: {e}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| format!("{name} failed: {status}"))
}

/// メニューはログインシェルのPATHを引き継がないため、実行ファイルを絶対パスで指す。
/// TryExecにより、本体を削除した後はメニューに表示されない。
fn entry_for(executable: &Path) -> Result<String, String> {
    let path = executable
        .to_str()
        .filter(|p| !p.contains(char::is_control))
        .ok_or("the executable path cannot be written to a menu entry")?;
    let value = path.replace('\\', r"\\");
    let mut quoted = String::new();
    for c in path.chars() {
        match c {
            // Execの引用と、desktop fileの文字列値の二段階でエスケープされる。
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => {
                quoted.push_str(r"\\");
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    Ok(ENTRY
        .replace("TryExec=dm-tool\n", &format!("TryExec={value}\n"))
        .replace(
            "\nExec=dm-tool gui\n",
            &format!("\nExec=\"{quoted}\" gui\n"),
        ))
}

#[cfg(test)]
#[test]
fn menu_entry_points_to_the_running_executable() {
    let entry = entry_for(Path::new("/opt/motor tools/50%/$a/dm-tool")).unwrap();
    assert!(entry.contains("\nTryExec=/opt/motor tools/50%/$a/dm-tool\n"));
    assert!(entry.contains("\nExec=\"/opt/motor tools/50%%/\\\\$a/dm-tool\" gui\n"));
    assert!(!entry.contains("=dm-tool"));
    assert!(entry_for(Path::new("/tmp/a\nb")).is_err());
}
