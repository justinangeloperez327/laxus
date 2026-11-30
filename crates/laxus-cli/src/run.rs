//! Running the application through cargo.

#[allow(unused_imports)]
use super::*;

// ----------------------------------------------------------------- running

pub(super) fn cargo(root: &Path, args: &[String]) -> Res<ExitCode> {
    let status = Command::new("cargo")
        .args(args)
        .current_dir(root)
        .status()
        .map_err(|e| format!("failed to run cargo: {e}"))?;
    Ok(if status.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(status.code().unwrap_or(1) as u8)
    })
}

pub(super) fn has_cargo_watch() -> bool {
    Command::new("cargo")
        .args(["watch", "--version"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub(super) fn serve(raw: &[String]) -> Res<ExitCode> {
    let p = Project::find(false)?;
    let no_reload = raw.iter().any(|a| a == "--no-reload");
    let rest: Vec<String> = raw
        .iter()
        .filter(|a| *a != "--no-reload")
        .cloned()
        .collect();
    if !no_reload && has_cargo_watch() {
        let cmd = format!("run --quiet -- serve {}", rest.join(" "));
        return cargo(
            &p.root,
            &[
                "watch".into(),
                "-q".into(),
                "-x".into(),
                cmd.trim().to_string(),
            ],
        );
    }
    let mut args = vec!["run".into(), "--quiet".into(), "--".into(), "serve".into()];
    args.extend(rest);
    cargo(&p.root, &args)
}

/// Runs an application command: `cargo run --quiet -- <args>`.
pub(super) fn proxy(raw: &[String]) -> Res<ExitCode> {
    let p = Project::find(false)?;
    let mut args = vec!["run".into(), "--quiet".into(), "--".into()];
    args.extend(raw.iter().cloned());
    cargo(&p.root, &args)
}
