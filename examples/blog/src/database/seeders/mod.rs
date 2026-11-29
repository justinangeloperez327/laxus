//! Maintained by `laxus make:seeder`: every seeder in this folder is listed below.

use laxus::db::Seeder;

pub mod database_seeder;
pub mod post_seeder;

pub fn all() -> Vec<Box<dyn Seeder>> {
    vec![
        Box::new(database_seeder::DatabaseSeeder),
        Box::new(post_seeder::PostSeeder),
    ]
}
