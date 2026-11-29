//! Maintained by `laxus make:migration`: every migration in this folder is listed below.

use laxus::db::Migration;

mod m0001_01_01_000000_create_users_table;

pub fn all() -> Vec<Box<dyn Migration>> {
    vec![
        Box::new(m0001_01_01_000000_create_users_table::CreateUsersTable),
    ]
}
