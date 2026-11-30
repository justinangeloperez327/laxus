//! Procedural macros for Laxus: `#[derive(Model)]` and `#[derive(Validate)]`.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Expr, Fields, Ident, Lit, LitStr, parse_macro_input};

mod model;
mod validate;

#[allow(unused_imports)]
use model::*;
#[allow(unused_imports)]
use validate::*;

fn named_fields(input: &DeriveInput) -> syn::Result<Vec<&syn::Field>> {
    match &input.data {
        Data::Struct(s) => match &s.fields {
            Fields::Named(f) => Ok(f.named.iter().collect()),
            _ => Err(syn::Error::new_spanned(
                input,
                "LAX1001: expected a struct with named fields",
            )),
        },
        _ => Err(syn::Error::new_spanned(input, "LAX1001: expected a struct")),
    }
}

/// Implements `laxus::db::Model`.
///
/// Struct attribute: `#[model(table = "posts", primary_key = "id", timestamps, soft_deletes, fillable(title, body))]`.
/// Field attribute: `#[model(skip)]` excludes a field from the table (it must implement `Default`).
///
/// Also generates column-name constants: `Post::TITLE == "title"`.
#[proc_macro_derive(Model, attributes(model))]
pub fn derive_model(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    model_impl(&input)
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}

/// Implements `laxus::validation::Validate` from `#[validate(...)]` field attributes.
#[proc_macro_derive(Validate, attributes(validate))]
pub fn derive_validate(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    validate_impl(&input)
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}
