use laxus::clap::{Arg, ArgMatches};
use laxus::prelude::*;

use crate::models::Post;

/// `laxus digest:send --limit 5`: prints the latest published posts (scheduled daily).
pub struct SendDigest;

#[async_trait]
impl Command for SendDigest {
    fn name(&self) -> &str {
        "digest:send"
    }

    fn description(&self) -> &str {
        "Print a digest of the latest published posts"
    }

    fn configure(&self, cmd: laxus::clap::Command) -> laxus::clap::Command {
        cmd.arg(Arg::new("limit").long("limit").default_value("5"))
    }

    async fn handle(&self, app: &Application, args: &ArgMatches) -> Result<()> {
        let limit: u64 = args
            .get_one::<String>("limit")
            .and_then(|l| l.parse().ok())
            .unwrap_or(5);
        let db = app.db()?;
        let posts = Post::query(&db)
            .scope(Post::published)
            .latest()
            .limit(limit)
            .get()
            .await?;
        println!("Latest {} post(s):", posts.len());
        for p in posts {
            println!("  #{} {}", p.id, p.title);
        }
        Ok(())
    }
}
