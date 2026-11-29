pub mod commands;

use laxus::console::{Command, command};
use laxus::prelude::*;

/// Console commands available as `laxus <name>`.
pub fn commands() -> Vec<Arc<dyn Command>> {
    let mut list = commands::all();
    list.push(command(
        "inspire",
        "Display an inspiring quote",
        |_app, _args| async {
            println!("Simplicity is the ultimate sophistication. — Leonardo da Vinci");
            Ok(())
        },
    ));
    list
}
