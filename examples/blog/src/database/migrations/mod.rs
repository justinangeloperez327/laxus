//! Maintained by `laxus make:migration`: every migration in this folder is listed below.

use laxus::db::Migration;

mod m0001_01_01_000000_create_users_table;
mod m2026_11_27_132045_create_posts_table;
mod m2026_11_27_132046_create_comments_table;
mod m2026_11_27_132047_create_jobs_tables;
mod m2026_11_27_132048_add_slug_to_posts_table;
mod m2026_11_29_084526_create_api_tokens_table;
mod m2026_11_29_091951_create_password_reset_tokens_table;
mod m2026_11_29_091952_add_email_verified_at_to_users_table;

pub fn all() -> Vec<Box<dyn Migration>> {
    vec![
        Box::new(m0001_01_01_000000_create_users_table::CreateUsersTable),
        Box::new(m2026_11_27_132045_create_posts_table::CreatePostsTable),
        Box::new(m2026_11_27_132046_create_comments_table::CreateCommentsTable),
        Box::new(m2026_11_27_132047_create_jobs_tables::CreateJobsTables),
        Box::new(m2026_11_27_132048_add_slug_to_posts_table::AddSlugToPostsTable),
        Box::new(m2026_11_29_084526_create_api_tokens_table::CreateApiTokensTable),
        Box::new(
            m2026_11_29_091951_create_password_reset_tokens_table::CreatePasswordResetTokensTable,
        ),
        Box::new(
            m2026_11_29_091952_add_email_verified_at_to_users_table::AddEmailVerifiedAtToUsersTable,
        ),
    ]
}
