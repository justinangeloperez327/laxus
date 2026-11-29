//! Procedural macros for Laxus: `#[derive(Model)]` and `#[derive(Validate)]`.

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Expr, Fields, Ident, Lit, LitStr, parse_macro_input};

fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn plural(word: &str) -> String {
    if word.ends_with('y')
        && !word.ends_with("ay")
        && !word.ends_with("ey")
        && !word.ends_with("oy")
    {
        format!("{}ies", &word[..word.len() - 1])
    } else if word.ends_with('s')
        || word.ends_with('x')
        || word.ends_with("ch")
        || word.ends_with("sh")
    {
        format!("{word}es")
    } else {
        format!("{word}s")
    }
}

fn named_fields(input: &DeriveInput) -> syn::Result<Vec<&syn::Field>> {
    match &input.data {
        Data::Struct(s) => match &s.fields {
            Fields::Named(f) => Ok(f.named.iter().collect()),
            _ => Err(syn::Error::new_spanned(
                input,
                "expected a struct with named fields",
            )),
        },
        _ => Err(syn::Error::new_spanned(input, "expected a struct")),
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

fn model_impl(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let name = &input.ident;
    let base = snake(&name.to_string());
    let mut table = plural(&base);
    let mut pk = "id".to_string();
    let mut timestamps = false;
    let mut soft_deletes = false;
    let mut fillable: Vec<String> = vec![];

    for attr in input.attrs.iter().filter(|a| a.path().is_ident("model")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("table") {
                table = meta.value()?.parse::<LitStr>()?.value();
            } else if meta.path.is_ident("primary_key") {
                pk = meta.value()?.parse::<LitStr>()?.value();
            } else if meta.path.is_ident("timestamps") {
                timestamps = true;
            } else if meta.path.is_ident("soft_deletes") {
                soft_deletes = true;
            } else if meta.path.is_ident("fillable") {
                meta.parse_nested_meta(|inner| {
                    fillable.push(
                        inner
                            .path
                            .get_ident()
                            .map(|i| i.to_string())
                            .unwrap_or_default(),
                    );
                    Ok(())
                })?;
            } else {
                return Err(meta.error("unknown model attribute"));
            }
            Ok(())
        })?;
    }

    let mut columns = vec![];
    let mut skipped = vec![];
    for f in named_fields(input)? {
        let ident = f.ident.clone().unwrap();
        let mut skip = false;
        for attr in f.attrs.iter().filter(|a| a.path().is_ident("model")) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("skip") {
                    skip = true;
                    Ok(())
                } else {
                    Err(meta.error("unknown field attribute (expected `skip`)"))
                }
            })?;
        }
        if skip {
            skipped.push(ident)
        } else {
            columns.push(ident)
        }
    }

    let col_names: Vec<String> = columns
        .iter()
        .map(|c| c.to_string().trim_start_matches("r#").to_string())
        .collect();
    if !col_names.contains(&pk) {
        return Err(syn::Error::new_spanned(
            name,
            format!("model has no primary key field `{pk}`"),
        ));
    }
    for required in timestamps
        .then_some(["created_at", "updated_at"])
        .into_iter()
        .flatten()
    {
        if !col_names.iter().any(|c| c == required) {
            return Err(syn::Error::new_spanned(
                name,
                format!("`timestamps` requires a `{required}` field"),
            ));
        }
    }
    if soft_deletes && !col_names.iter().any(|c| c == "deleted_at") {
        return Err(syn::Error::new_spanned(
            name,
            "`soft_deletes` requires a `deleted_at` field",
        ));
    }

    let consts = columns.iter().zip(&col_names).map(|(_, n)| {
        let c = format_ident!("{}", n.to_uppercase());
        quote! { pub const #c: &'static str = #n; }
    });
    let from_row = columns
        .iter()
        .zip(&col_names)
        .map(|(i, n)| quote! { #i: row.get(#n)? });
    let skip_init = skipped
        .iter()
        .map(|i| quote! { #i: ::core::default::Default::default() });
    let to_values = columns.iter().zip(&col_names).map(|(i, n)| {
        quote! { (#n, ::laxus::db::Value::from(::core::clone::Clone::clone(&self.#i))) }
    });
    let setters = columns.iter().zip(&col_names).map(|(i, n)| {
        quote! { #n => { self.#i = ::laxus::db::FromValue::from_value(value)?; } }
    });
    let fillable_lits = fillable.iter();
    let (impl_g, ty_g, where_g) = input.generics.split_for_impl();

    Ok(quote! {
        impl #impl_g #name #ty_g #where_g {
            #(#consts)*
        }

        impl #impl_g ::laxus::db::Model for #name #ty_g #where_g {
            const TABLE: &'static str = #table;
            const PRIMARY_KEY: &'static str = #pk;
            const COLUMNS: &'static [&'static str] = &[#(#col_names),*];
            const FILLABLE: &'static [&'static str] = &[#(#fillable_lits),*];
            const TIMESTAMPS: bool = #timestamps;
            const SOFT_DELETES: bool = #soft_deletes;
            const ROUTE_PARAM: &'static str = #base;

            fn from_row(row: &::laxus::db::Row) -> ::laxus::Result<Self> {
                ::core::result::Result::Ok(Self { #(#from_row,)* #(#skip_init,)* })
            }

            fn to_values(&self) -> ::std::vec::Vec<(&'static str, ::laxus::db::Value)> {
                ::std::vec![#(#to_values),*]
            }

            fn set_column(&mut self, column: &str, value: ::laxus::db::Value) -> ::laxus::Result<()> {
                match column {
                    #(#setters)*
                    other => return ::core::result::Result::Err(::laxus::Error::msg(
                        ::std::format!("model `{}` has no column `{}`", ::core::stringify!(#name), other))),
                }
                ::core::result::Result::Ok(())
            }
        }
    })
}

enum Rule {
    Flag(String),
    Value(String, Expr),
}

/// Implements `laxus::validation::Validate` from `#[validate(...)]` field attributes.
#[proc_macro_derive(Validate, attributes(validate))]
pub fn derive_validate(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    validate_impl(&input)
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}

fn lit_str(e: &Expr) -> syn::Result<String> {
    match e {
        Expr::Lit(l) => match &l.lit {
            Lit::Str(s) => Ok(s.value()),
            other => Err(syn::Error::new_spanned(other, "expected a string")),
        },
        other => Err(syn::Error::new_spanned(other, "expected a string")),
    }
}

fn validate_impl(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let name = &input.ident;
    let mut blocks = vec![];
    for f in named_fields(input)? {
        let ident = f.ident.clone().unwrap();
        let field = ident.to_string().trim_start_matches("r#").to_string();
        let mut rules: Vec<Rule> = vec![];
        for attr in f.attrs.iter().filter(|a| a.path().is_ident("validate")) {
            attr.parse_nested_meta(|meta| {
                let key = meta
                    .path
                    .get_ident()
                    .map(|i| i.to_string())
                    .ok_or_else(|| meta.error("expected a rule name"))?;
                if meta.input.peek(syn::Token![=]) {
                    let expr: Expr = meta.value()?.parse()?;
                    rules.push(Rule::Value(key, expr));
                } else if meta.input.peek(syn::token::Paren) {
                    let content;
                    syn::parenthesized!(content in meta.input);
                    let expr: Expr = content.parse()?;
                    rules.push(Rule::Value(key, expr));
                } else {
                    rules.push(Rule::Flag(key));
                }
                Ok(())
            })?;
        }
        if rules.is_empty() {
            continue;
        }
        let required = rules
            .iter()
            .any(|r| matches!(r, Rule::Flag(k) if k == "required"));
        let mut checks = vec![];
        for rule in &rules {
            let check = match rule {
                Rule::Flag(k) => match k.as_str() {
                    "required" => continue,
                    "email" | "url" | "numeric" | "integer" | "alpha" | "alpha_num"
                    | "alpha_dash" | "accepted" | "date" | "file" | "image" => {
                        let f = Ident::new(k, Span::call_site());
                        quote! { rules::#f(__v) }
                    }
                    "confirmed" => quote! { rules::confirmed(__v, __ctx, #field) },
                    other => {
                        return Err(syn::Error::new_spanned(
                            &ident,
                            format!("unknown validation rule `{other}`"),
                        ));
                    }
                },
                Rule::Value(k, e) => match k.as_str() {
                    "min" | "max" => {
                        let f = Ident::new(k, Span::call_site());
                        quote! { rules::#f(__v, (#e) as f64) }
                    }
                    "in_list" | "not_in" | "regex" | "mimes" | "mimetypes" => {
                        let f = Ident::new(k, Span::call_site());
                        let s = lit_str(e)?;
                        quote! { rules::#f(__v, #s) }
                    }
                    "same" => {
                        let s = lit_str(e)?;
                        quote! { rules::same(__v, __ctx, #s) }
                    }
                    "unique" | "exists" => {
                        let f = Ident::new(k, Span::call_site());
                        let s = lit_str(e)?;
                        quote! { rules::#f(__v, __ctx, #s, #field).await }
                    }
                    "custom" => quote! {
                        (#e)(__v).map_err(::laxus::validation::Failure::message)
                    },
                    other => {
                        return Err(syn::Error::new_spanned(
                            &ident,
                            format!("unknown validation rule `{other}`"),
                        ));
                    }
                },
            };
            checks.push(quote! {
                if let ::core::result::Result::Err(__f) = #check {
                    __errors.add(#field, __ctx.message(&__f, #field));
                }
            });
        }
        let missing = if required {
            quote! { __errors.add(#field, __ctx.message(&::laxus::validation::Failure::new("required"), #field)); }
        } else {
            quote! {}
        };
        blocks.push(quote! {
            {
                let __v = &self.#ident;
                if !::laxus::validation::RuleValue::present(__v) {
                    #missing
                } else {
                    #(#checks)*
                }
            }
        });
    }
    let (impl_g, ty_g, where_g) = input.generics.split_for_impl();
    Ok(quote! {
        #[::laxus::async_trait]
        impl #impl_g ::laxus::validation::Validate for #name #ty_g #where_g {
            async fn validate(&self, __ctx: &::laxus::validation::Context<'_>)
                -> ::core::result::Result<(), ::laxus::ValidationErrors>
            {
                #[allow(unused_imports)]
                use ::laxus::validation::rules;
                let mut __errors = ::laxus::ValidationErrors::new();
                #(#blocks)*
                __errors.into_result()
            }
        }
    })
}
