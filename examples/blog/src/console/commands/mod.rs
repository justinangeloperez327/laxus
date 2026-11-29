//! Maintained by `laxus make:command`: every command in this folder is listed below.

#[allow(unused_imports)]
use laxus::prelude::*;

pub mod send_digest;

pub fn all() -> Vec<Arc<dyn laxus::console::Command>> {
    vec![Arc::new(send_digest::SendDigest)]
}
