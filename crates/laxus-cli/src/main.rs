//! `laxus`: create projects, generate code and run application commands.

mod args;
mod auth_gen;
mod generators;
mod new_project;
mod project;
mod run;
mod skeleton;

#[allow(unused_imports)]
pub use args::*;
#[allow(unused_imports)]
pub use auth_gen::*;
#[allow(unused_imports)]
pub use generators::*;
#[allow(unused_imports)]
pub use new_project::*;
#[allow(unused_imports)]
pub use project::*;
#[allow(unused_imports)]
pub use run::*;
#[allow(unused_imports)]
pub use skeleton::*;

mod auth_stubs;
mod names;
mod stubs;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use names::{plural, snake, strip_suffix, studly, title};

type Res<T = ()> = Result<T, String>;

const DEFAULT_GIT: &str = "https://github.com/justinangeloperez327/laxus";

const HELP: &str = "\
Laxus — a Laravel-inspired framework for Rust

USAGE:
    laxus <command> [arguments] [options]

PROJECT
    new <name>               Create a new application
                               --laxus-path <dir>  use a local laxus checkout
                               --laxus-git <url>   use a git repository
    serve [--port N]         Run the dev server (auto-reloads with cargo-watch; --no-reload to disable)

GENERATORS (run inside a project; --force overwrites)
    make:model <Name>        -m migration, -f factory, -s seeder, -c controller, -a all, --api
    make:controller <Name>   --resource, --api [--model Post]; Admin/PostController for subfolders
    make:migration <name>    --create=<table>, --table=<table> (inferred from create_x_table / add_y_to_x_table)
    make:seeder <Name>
    make:factory <Name>      [--model Post]
    make:middleware <Name>
    make:request <Name>
    make:event <Name>
    make:listener <Name>     --event=<Event>
    make:job <Name>
    make:mail <Name>
    make:policy <Name>       [--model Post]
    make:provider <Name>
    make:command <Name>      [--command=signature]
    make:resource <Name>     API resource (JSON shape) for a model [--model Post]
    make:notification <Name> Mail/database notification (also make:notifications-table)
    make:test <Name>
    make:auth                Login, registration, dashboard and logout
    make:session-table       Migration for the database session driver
    make:cache-table         Migration for the database cache store
    make:queue-table         Migration for the database queue driver
    make:tokens-table        Migration for API tokens
    stub:publish             Copy generator stubs to stubs/ for customisation

APPLICATION COMMANDS (compiled into your app; run `laxus list` for all)
    migrate, migrate:rollback, migrate:fresh, migrate:status, db:seed,
    route:list, queue:work, schedule:run, schedule:work, key:generate,
    down, up, cache:clear, about, …
";

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = raw.first().cloned() else {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    };
    let rest = &raw[1..];
    let args = Args::parse(rest);
    let result: Res<ExitCode> = match cmd.as_str() {
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(ExitCode::SUCCESS)
        }
        "--version" | "-V" | "version" => {
            println!("laxus {}", env!("CARGO_PKG_VERSION"));
            Ok(ExitCode::SUCCESS)
        }
        "new" => cmd_new(&args).map(|_| ExitCode::SUCCESS),
        "stub:publish" => stub_publish(&args).map(|_| ExitCode::SUCCESS),
        "serve" => serve(rest),
        c if c.starts_with("make:") => {
            generate(&c["make:".len()..], &args).map(|_| ExitCode::SUCCESS)
        }
        _ => proxy(&raw),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_names() {
        let a = Args::parse(&["Admin/Reports/SalesController".to_string()]);
        assert_eq!(
            a.nested_name("controller").unwrap(),
            (
                vec!["Admin".to_string(), "Reports".to_string()],
                "SalesController".to_string()
            )
        );
        for bad in ["Admin//Post", "../Post", "Admin/1Post", "/Post", "Admin/"] {
            assert!(
                Args::parse(&[bad.to_string()]).nested_name("x").is_err(),
                "{bad:?}"
            );
        }
        assert!(
            Args::parse(&["Admin/Post".to_string()])
                .name("model")
                .is_err(),
            "flat generators reject folders"
        );
    }

    #[test]
    fn rejects_names_that_cannot_be_identifiers() {
        for bad in ["Api/Thing", "../x", "1Post", "Post Name", "a.b", ""] {
            let a = Args::parse(&[bad.to_string()]);
            assert!(a.name("controller").is_err(), "{bad:?} was accepted");
        }
        for good in ["Post", "BlogPost", "post_comment", "add-slug"] {
            assert!(
                Args::parse(&[good.to_string()]).name("x").is_ok(),
                "{good:?}"
            );
        }
    }

    #[test]
    fn parses_args() {
        let raw: Vec<String> = [
            "Post",
            "-mfs",
            "--api",
            "--model",
            "Article",
            "--create=posts",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let a = Args::parse(&raw);
        assert_eq!(a.positional, vec!["Post"]);
        assert!(a.has(&["m"]) && a.has(&["f"]) && a.has(&["s"]) && a.has(&["api"]));
        assert_eq!(a.value("model").as_deref(), Some("Article"));
        assert_eq!(a.value("create").as_deref(), Some("posts"));
    }

    #[test]
    fn infers_migration_kind() {
        let a = Args::default();
        assert_eq!(
            migration_kind("create_posts_table", &a),
            ("create", Some("posts".into()))
        );
        assert_eq!(
            migration_kind("add_slug_to_posts_table", &a),
            ("update", Some("posts".into()))
        );
        assert_eq!(migration_kind("backfill_things", &a), ("blank", None));
    }

    #[test]
    fn struct_and_package_names() {
        assert_eq!(
            struct_name("use x;\npub struct CreatePosts;\n").as_deref(),
            Some("CreatePosts")
        );
        assert_eq!(
            package_name("[package]\nname = \"my-app\"\n").as_deref(),
            Some("my-app")
        );
        assert_eq!(
            render("a {{x}} {{ y }}", &[("x", "1"), ("y", "2")]),
            "a 1 {{ y }}"
        );
    }
}
