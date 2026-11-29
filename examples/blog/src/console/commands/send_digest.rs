use laxus::clap::{Arg, ArgMatches};
use laxus::prelude::*;

pub struct SendDigest;

#[async_trait]
impl Command for SendDigest {
    fn name(&self) -> &str {
        "digest:send"
    }

    fn description(&self) -> &str {
        "Command description"
    }

    fn configure(&self, cmd: laxus::clap::Command) -> laxus::clap::Command {
        cmd.arg(Arg::new("name").long("name").help("An example option"))
    }

    async fn handle(&self, _app: &Application, args: &ArgMatches) -> Result<()> {
        let name = args
            .get_one::<String>("name")
            .map(String::as_str)
            .unwrap_or("world");
        println!("Hello, {name}!");
        Ok(())
    }
}
