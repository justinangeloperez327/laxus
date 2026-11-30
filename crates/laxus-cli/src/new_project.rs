//! `laxus new`.

#[allow(unused_imports)]
use super::*;

// --------------------------------------------------------------------- new

pub(super) fn app_key() -> String {
    use base64::Engine;
    use rand::RngCore;
    let mut key = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut key);
    format!(
        "base64:{}",
        base64::engine::general_purpose::STANDARD.encode(key)
    )
}

pub(super) fn laxus_dependency(args: &Args) -> Res<String> {
    if let Some(path) = args
        .value("laxus-path")
        .or_else(|| std::env::var("LAXUS_PATH").ok())
    {
        let mut p = PathBuf::from(&path);
        if p.join("crates/laxus/Cargo.toml").exists() {
            p = p.join("crates/laxus");
        }
        let p = std::fs::canonicalize(&p).map_err(|e| format!("--laxus-path {path}: {e}"))?;
        return Ok(format!(
            "{{ path = \"{}\" }}",
            p.display().to_string().replace('\\', "/")
        ));
    }
    let git = args
        .value("laxus-git")
        .unwrap_or_else(|| DEFAULT_GIT.to_string());
    Ok(format!("{{ git = \"{git}\" }}"))
}

pub(super) fn cmd_new(args: &Args) -> Res {
    let name = args.name("project")?;
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        || name.starts_with(|c: char| c.is_ascii_digit())
    {
        return Err(format!(
            "`{name}` is not a valid package name (use letters, digits, - and _)"
        ));
    }
    let root = std::env::current_dir()
        .map_err(|e| e.to_string())?
        .join(&name);
    if root.exists()
        && std::fs::read_dir(&root)
            .map(|mut d| d.next().is_some())
            .unwrap_or(false)
        && !args.has(&["force"])
    {
        return Err(format!(
            "directory `{name}` already exists and is not empty"
        ));
    }
    let app_name = name.to_lowercase();
    let app_crate = app_name.replace('-', "_");
    let app_title = title(&name);
    let dep = laxus_dependency(args)?;
    let key = app_key();
    let vars = [
        ("app_name", app_name.as_str()),
        ("app_crate", app_crate.as_str()),
        ("app_title", app_title.as_str()),
        ("laxus_dep", dep.as_str()),
        ("app_key", key.as_str()),
    ];
    println!("Creating Laxus application `{name}`");
    for (rel, contents) in SKELETON {
        let rel = match *rel {
            "Cargo.toml.stub" => "Cargo.toml",
            "README.md.stub" => "README.md",
            "gitignore.stub" => ".gitignore",
            "env.stub" => ".env",
            other => other,
        };
        let text = render(contents, &vars);
        write(&root.join(rel), &text)?;
        if rel == ".env" {
            write(&root.join(".env.example"), &text.replace(&key, ""))?;
        }
    }
    for dir in [
        "storage/app/public",
        "storage/framework/sessions",
        "storage/framework/cache",
        "storage/logs",
    ] {
        write(&root.join(dir).join(".gitignore"), "*\n!.gitignore\n")?;
    }
    write(
        &root.join("storage/app/.gitignore"),
        "*\n!public/\n!.gitignore\n",
    )?;
    write(&root.join("database/.gitignore"), "*.sqlite*\n")?;
    println!(
        "\n  Application ready!\n\n    cd {name}\n    laxus migrate\n    laxus serve\n\n  Then open http://localhost:8000\n"
    );
    Ok(())
}
