//! `folk uninstall` — stops managed SearXNG & background daemon and removes all Folk
//! state, caches, SearXNG runtime, and user-local binaries cleanly.
use crate::agent::{self, folk_home_dir, managed_searxng_pid, stop_searxng};
use crate::daemon;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Default)]
pub struct UninstallOptions {
    pub dry_run: bool,
    pub yes: bool,
    pub keep_sessions: bool,
}

#[derive(Clone, Debug, Default)]
pub struct UninstallPlan {
    pub searxng_pid: Option<u32>,
    pub dirs_to_remove: Vec<PathBuf>,
    pub files_to_remove: Vec<PathBuf>,
    pub pacman_pkg_installed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct UninstallReport {
    pub stopped_daemon: bool,
    pub stopped_searxng: bool,
    pub removed_paths: Vec<PathBuf>,
    pub errors: Vec<String>,
    pub pacman_pkg_installed: bool,
}

fn check_pacman_pkg_installed() -> bool {
    Command::new("pacman")
        .args(["-Qq", "folk"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub fn build_uninstall_plan(
    home_dir: Option<&Path>,
    folk_home: &Path,
    keep_sessions: bool,
    check_pacman: bool,
) -> UninstallPlan {
    let mut plan = UninstallPlan {
        searxng_pid: managed_searxng_pid(),
        pacman_pkg_installed: check_pacman && check_pacman_pkg_installed(),
        ..UninstallPlan::default()
    };

    let default_folk_home = home_dir.is_some_and(|home| folk_home == home.join(".folk"));
    if default_folk_home && !keep_sessions {
        add_entry_to_plan(folk_home, &mut plan);
    } else if default_folk_home && is_real_directory(folk_home) {
        let mut entries: Vec<PathBuf> = fs::read_dir(folk_home)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .collect();
        entries.sort();
        for path in entries {
            if keep_sessions && path.file_name().and_then(|n| n.to_str()) == Some("sessions") {
                continue;
            }
            add_entry_to_plan(&path, &mut plan);
        }
    } else if is_real_directory(folk_home) {
        let runtime = folk_home.join("searxng");
        if is_real_directory(&runtime) && agent::is_managed_runtime(&runtime) {
            plan.dirs_to_remove.push(runtime);
        }
    }

    if let Some(home) = home_dir {
        for rel_dir in [".cache/folk", ".config/folk", ".local/share/folk"] {
            let p = home.join(rel_dir);
            if p != folk_home && has_safe_parents(home, Path::new(rel_dir)) {
                add_entry_to_plan(&p, &mut plan);
            }
        }
        for rel_file in [
            ".local/bin/folk",
            ".local/bin/folk-gui",
            ".cargo/bin/folk",
            ".cargo/bin/folk-gui",
            ".local/share/applications/folk.desktop",
            ".local/share/icons/hicolor/128x128/apps/folk.png",
            ".local/share/icons/hicolor/512x512/apps/folk.png",
            ".local/share/icons/hicolor/scalable/apps/folk.svg",
        ] {
            let p = home.join(rel_file);
            if has_safe_parents(home, Path::new(rel_file)) {
                add_file_to_plan(&p, &mut plan);
            }
        }
    }

    plan
}

fn is_real_directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_dir())
}

fn has_safe_parents(root: &Path, relative: &Path) -> bool {
    let mut components = relative.components().peekable();
    let mut path = root.to_path_buf();
    while let Some(component) = components.next() {
        if components.peek().is_none() {
            break;
        }
        path.push(component);
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            return false;
        };
        if !metadata.file_type().is_dir() {
            return false;
        }
    }
    true
}

fn add_entry_to_plan(path: &Path, plan: &mut UninstallPlan) {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return;
    };
    if metadata.file_type().is_dir() {
        plan.dirs_to_remove.push(path.to_path_buf());
    } else {
        plan.files_to_remove.push(path.to_path_buf());
    }
}

fn add_file_to_plan(path: &Path, plan: &mut UninstallPlan) {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return;
    };
    if !metadata.file_type().is_dir() {
        plan.files_to_remove.push(path.to_path_buf());
    }
}

fn remove_dir_entry(path: &Path) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    if metadata.file_type().is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

pub fn execute_uninstall_plan(plan: &UninstallPlan, stop_services: bool) -> UninstallReport {
    let mut report = UninstallReport {
        pacman_pkg_installed: plan.pacman_pkg_installed,
        ..UninstallReport::default()
    };

    if stop_services {
        match daemon::stop() {
            Ok(message) => {
                report.stopped_daemon = message.starts_with("daemon stopped (pid ");
            }
            Err(err) => {
                report.errors.push(format!("failed to stop daemon: {err}"));
                return report;
            }
        }
        if plan.searxng_pid.is_some() || agent::searxng_pid_path().exists() {
            match stop_searxng() {
                Ok(msg) => report.stopped_searxng = msg.starts_with("Stopped"),
                Err(err) => {
                    report
                        .errors
                        .push(format!("failed to stop managed SearXNG: {err}"));
                    return report;
                }
            }
        }
    }

    for f in &plan.files_to_remove {
        match fs::remove_file(f) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Ok(()) => report.removed_paths.push(f.clone()),
            Err(e) => report
                .errors
                .push(format!("failed to remove {}: {e}", f.display())),
        }
    }

    for d in &plan.dirs_to_remove {
        match remove_dir_entry(d) {
            Ok(()) => report.removed_paths.push(d.clone()),
            Err(e) => report
                .errors
                .push(format!("failed to remove {}: {e}", d.display())),
        }
    }

    report
}

pub fn run_uninstall_cli(args: &[String]) -> Result<(), String> {
    let mut opts = UninstallOptions::default();
    for a in args.iter().skip(1) {
        match a.as_str() {
            "-y" | "--yes" => opts.yes = true,
            "--dry-run" => opts.dry_run = true,
            "--keep-sessions" => opts.keep_sessions = true,
            "-h" | "--help" => {
                println!(
                    "Usage: folk uninstall [--yes|-y] [--dry-run] [--keep-sessions]\n\n\
Stops Folk's managed SearXNG runtime and background daemon, then removes all Folk\n\
data, caches, managed SearXNG (~/.folk/searxng), settings, sessions, and user-local binaries."
                );
                return Ok(());
            }
            other => return Err(format!("unknown uninstall option: {other}")),
        }
    }

    let home = env::var("HOME").ok().filter(|s| !s.is_empty()).map(PathBuf::from);
    let fhome = folk_home_dir();
    let keep_custom_folk_home = home
        .as_deref()
        .is_none_or(|home| fhome != home.join(".folk"))
        && fhome.symlink_metadata().is_ok();
    let plan = build_uninstall_plan(home.as_deref(), &fhome, opts.keep_sessions, true);

    println!("Folk uninstall plan:");
    if let Some(pid) = plan.searxng_pid {
        println!("  - Stop managed SearXNG (PID {pid})");
    }
    if fhome.join("daemon.json").exists() {
        println!("  - Stop Folk background daemon");
    }
    if keep_custom_folk_home {
        println!(
            "  - Keep custom FOLK_HOME {} except for marked Folk-managed search data",
            fhome.display()
        );
    }
    if plan.dirs_to_remove.is_empty() && plan.files_to_remove.is_empty() {
        println!("  - No Folk state directories or user files found.");
    } else {
        for d in &plan.dirs_to_remove {
            let extra = if d == &fhome && d.join("searxng").exists() {
                " (includes managed SearXNG, sessions, settings, widgets)"
            } else if d.file_name().and_then(|n| n.to_str()) == Some("searxng") {
                " (managed SearXNG runtime & venv)"
            } else {
                ""
            };
            println!("  - Remove dir:  {}{extra}", d.display());
        }
        for f in &plan.files_to_remove {
            println!("  - Remove file: {}", f.display());
        }
    }
    if plan.pacman_pkg_installed {
        println!("  - System package `folk` is installed via pacman (remove with `sudo pacman -Rns folk`).");
    }

    if opts.dry_run {
        println!("\nDry run complete; nothing was modified.");
        return Ok(());
    }

    if !opts.yes {
        print!("\nProceed and permanently remove all Folk data listed above? [y/N]: ");
        let _ = io::stdout().flush();
        let mut line = String::new();
        io::stdin()
            .read_line(&mut line)
            .map_err(|e| format!("failed to read confirmation: {e}"))?;
        let ans = line.trim().to_ascii_lowercase();
        if ans != "y" && ans != "yes" {
            println!("Aborted.");
            return Ok(());
        }
    }

    let report = execute_uninstall_plan(&plan, true);
    if report.stopped_searxng {
        println!("Stopped managed SearXNG.");
    }
    if report.stopped_daemon {
        println!("Stopped Folk background daemon.");
    }
    for p in &report.removed_paths {
        println!("Removed {}", p.display());
    }
    if report.pacman_pkg_installed {
        println!("\nTo also remove the system binaries (/usr/bin/folk, /usr/bin/folk-gui), run:");
        println!("  sudo pacman -Rns folk");
    }
    if !report.errors.is_empty() {
        return Err(report.errors.join("\n"));
    }
    if keep_custom_folk_home {
        println!(
            "\nFolk uninstall finished. Custom FOLK_HOME was kept at {}.",
            fhome.display()
        );
    } else {
        println!("\nFolk data and managed SearXNG uninstalled cleanly.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uninstall_plan_and_execution_clean_folk_home_searxng_and_caches() {
        let base = std::env::temp_dir().join(format!("folk-uninstall-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let fake_home = base.join("home");
        let fake_folk = fake_home.join(".folk");
        fs::create_dir_all(fake_folk.join("searxng/venv/bin")).unwrap();
        fs::create_dir_all(fake_folk.join("sessions/s1")).unwrap();
        fs::create_dir_all(fake_home.join(".cache/folk")).unwrap();
        fs::create_dir_all(fake_home.join(".local/bin")).unwrap();
        fs::write(fake_folk.join("settings.json"), "{}").unwrap();
        fs::write(fake_folk.join("searxng/settings.yml"), "use_default_settings: true").unwrap();
        fs::write(fake_home.join(".cache/folk/tmp"), "x").unwrap();
        fs::write(fake_home.join(".local/bin/folk"), "bin").unwrap();

        // 1. keep_sessions preserves sessions/ while removing searxng/, settings.json, and caches
        let keep_plan = build_uninstall_plan(Some(&fake_home), &fake_folk, true, false);
        assert!(keep_plan
            .dirs_to_remove
            .iter()
            .any(|d| d.ends_with("searxng")));
        assert!(!keep_plan
            .dirs_to_remove
            .iter()
            .any(|d| d.ends_with("sessions")));
        let rep_keep = execute_uninstall_plan(&keep_plan, false);
        assert!(rep_keep.errors.is_empty());
        assert!(!fake_folk.join("searxng").exists());
        assert!(!fake_folk.join("settings.json").exists());
        assert!(!fake_home.join(".cache/folk").exists());
        assert!(!fake_home.join(".local/bin/folk").exists());
        assert!(fake_folk.join("sessions/s1").exists());

        // 2. Full uninstall wipes ~/.folk completely
        let full_plan = build_uninstall_plan(Some(&fake_home), &fake_folk, false, false);
        assert!(full_plan.dirs_to_remove.contains(&fake_folk));
        let rep_full = execute_uninstall_plan(&full_plan, false);
        assert!(rep_full.errors.is_empty());
        assert!(!fake_folk.exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn custom_folk_home_is_preserved_without_an_ownership_marker() {
        let base =
            std::env::temp_dir().join(format!("folk-uninstall-custom-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let fake_home = base.join("home");
        let custom = fake_home.join("workspace-data");
        fs::create_dir_all(custom.join("sessions/s1")).unwrap();
        fs::create_dir_all(custom.join("unrelated-data")).unwrap();
        fs::write(custom.join("settings.json"), "{}").unwrap();
        fs::write(custom.join("unrelated-data/keep.txt"), "keep").unwrap();

        fs::create_dir_all(custom.join("searxng")).unwrap();
        fs::write(custom.join("searxng/.folk-managed"), "folk-searxng-v1\n").unwrap();
        let plan = build_uninstall_plan(Some(&fake_home), &custom, false, false);
        assert!(plan.dirs_to_remove.contains(&custom.join("searxng")));
        assert!(!plan.dirs_to_remove.contains(&custom));
        let report = execute_uninstall_plan(&plan, false);

        assert!(report.errors.is_empty());
        assert!(custom.join("settings.json").exists());
        assert!(custom.join("sessions/s1").exists());
        assert_eq!(
            fs::read_to_string(custom.join("unrelated-data/keep.txt")).unwrap(),
            "keep"
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn uninstall_removes_symlink_without_traversing_its_target() {
        use std::os::unix::fs::symlink;

        let base = std::env::temp_dir().join(format!(
            "folk-uninstall-symlink-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let fake_home = base.join("home");
        let target = base.join("outside");
        let cache_target = base.join("outside-cache");
        fs::create_dir_all(&fake_home).unwrap();
        fs::create_dir_all(&target).unwrap();
        fs::create_dir_all(cache_target.join("folk")).unwrap();
        fs::create_dir_all(fake_home.join(".local/bin/folk")).unwrap();
        fs::write(target.join("keep.txt"), "keep").unwrap();
        fs::write(cache_target.join("folk/keep.txt"), "keep").unwrap();
        fs::write(fake_home.join(".local/bin/folk/user-file"), "keep").unwrap();
        symlink(&target, fake_home.join(".folk")).unwrap();
        symlink(&cache_target, fake_home.join(".cache")).unwrap();

        let folk_home = fake_home.join(".folk");
        let plan = build_uninstall_plan(Some(&fake_home), &folk_home, false, false);
        let report = execute_uninstall_plan(&plan, false);

        assert!(report.errors.is_empty());
        assert!(!folk_home.symlink_metadata().is_ok());
        assert_eq!(fs::read_to_string(target.join("keep.txt")).unwrap(), "keep");
        assert_eq!(
            fs::read_to_string(cache_target.join("folk/keep.txt")).unwrap(),
            "keep"
        );
        assert_eq!(
            fs::read_to_string(fake_home.join(".local/bin/folk/user-file")).unwrap(),
            "keep"
        );
        let _ = fs::remove_dir_all(&base);
    }
}
