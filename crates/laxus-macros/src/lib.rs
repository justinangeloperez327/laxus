//! Procedural macros for Laxus: `#[derive(Model)]` and `#[derive(Validate)]`.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Expr, Fields, Ident, Lit, LitStr, parse_macro_input};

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

/// Struct-level `#[model(...)]` settings.
struct ModelAttrs {
    table: String,
    pk: String,
    timestamps: bool,
    soft_deletes: bool,
    fillable_idents: Vec<Ident>,
}

/// The struct's fields, split into columns and `#[model(skip)]` fields.
struct ModelColumns {
    columns: Vec<Ident>,
    column_types: Vec<syn::Type>,
    col_names: Vec<String>,
    skipped: Vec<Ident>,
}

fn parse_model_attrs(input: &DeriveInput) -> syn::Result<ModelAttrs> {
    let mut table = laxus_naming::table_name(&input.ident.to_string());
    let mut pk = "id".to_string();
    let mut timestamps = false;
    let mut soft_deletes = false;
    let mut fillable_idents: Vec<Ident> = vec![];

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
                    let ident = inner
                        .path
                        .get_ident()
                        .cloned()
                        .ok_or_else(|| inner.error("LAX1004: expected a column name"))?;
                    fillable_idents.push(ident);
                    Ok(())
                })?;
            } else {
                return Err(meta.error("LAX1002: unknown model attribute (expected table, primary_key, timestamps, soft_deletes or fillable)"));
            }
            Ok(())
        })?;
    }
    Ok(ModelAttrs {
        table,
        pk,
        timestamps,
        soft_deletes,
        fillable_idents,
    })
}

fn collect_columns(input: &DeriveInput) -> syn::Result<ModelColumns> {
    let mut columns = vec![];
    let mut column_types = vec![];
    let mut skipped = vec![];
    for f in named_fields(input)? {
        let Some(ident) = f.ident.clone() else {
            return Err(syn::Error::new_spanned(
                f,
                "LAX1001: expected a named field",
            ));
        };
        let mut skip = false;
        for attr in f.attrs.iter().filter(|a| a.path().is_ident("model")) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("skip") {
                    skip = true;
                    Ok(())
                } else {
                    Err(meta.error("LAX1003: unknown field attribute (expected `skip`)"))
                }
            })?;
        }
        if skip {
            skipped.push(ident)
        } else {
            columns.push(ident);
            column_types.push(f.ty.clone());
        }
    }
    let col_names: Vec<String> = columns
        .iter()
        .map(|c| c.to_string().trim_start_matches("r#").to_string())
        .collect();
    Ok(ModelColumns {
        columns,
        column_types,
        col_names,
        skipped,
    })
}

/// Errors LAX1010–LAX1015: metadata collisions, bad `fillable`, missing fields.
fn check_model(name: &Ident, attrs: &ModelAttrs, cols: &ModelColumns) -> syn::Result<()> {
    let ModelAttrs {
        pk,
        timestamps,
        soft_deletes,
        fillable_idents,
        ..
    } = attrs;
    let (timestamps, soft_deletes) = (*timestamps, *soft_deletes);
    let ModelColumns {
        columns,
        col_names,
        skipped,
        ..
    } = cols;
    // Generated column constants must not shadow the model's own metadata.
    const RESERVED: &[&str] = &[
        "TABLE",
        "PRIMARY_KEY",
        "COLUMNS",
        "FILLABLE",
        "TIMESTAMPS",
        "SOFT_DELETES",
        "ROUTE_PARAM",
    ];
    for (ident, n) in columns.iter().zip(col_names.iter()) {
        let constant = n.to_uppercase();
        if RESERVED.contains(&constant.as_str()) {
            return Err(syn::Error::new_spanned(
                ident,
                format!(
                    "LAX1010: field `{n}` would generate `{name}::{constant}`, which collides with model metadata; \
                     rename the field or mark it `#[model(skip)]`"
                ),
            ));
        }
    }
    for f in fillable_idents.iter() {
        let f_name = f.to_string();
        if !col_names.contains(&f_name) {
            let msg = if skipped.iter().any(|s| *s == f_name) {
                format!("LAX1012: `{f_name}` is marked `#[model(skip)]`, so it can't be fillable")
            } else {
                format!("LAX1011: `fillable` lists `{f_name}`, which is not a column of `{name}`")
            };
            return Err(syn::Error::new_spanned(f, msg));
        }
    }
    if !col_names.contains(pk) {
        return Err(syn::Error::new_spanned(
            name,
            format!("LAX1013: model has no primary key field `{pk}`"),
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
                format!(
                    "LAX1014: `timestamps` requires the field `{required}: Option<String>` (or `Option<NaiveDateTime>`)"
                ),
            ));
        }
    }
    if soft_deletes && !col_names.iter().any(|c| c == "deleted_at") {
        return Err(syn::Error::new_spanned(
            name,
            "LAX1015: `soft_deletes` requires the field `deleted_at: Option<String>` (or `Option<NaiveDateTime>`)",
        ));
    }
    Ok(())
}

fn model_impl(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let name = &input.ident;
    let base = laxus_naming::snake(&name.to_string());
    let attrs = parse_model_attrs(input)?;
    let cols = collect_columns(input)?;
    check_model(name, &attrs, &cols)?;
    let ModelAttrs {
        table,
        pk,
        timestamps,
        soft_deletes,
        fillable_idents,
    } = attrs;
    let ModelColumns {
        columns,
        column_types,
        col_names,
        skipped,
    } = cols;
    let fillable: Vec<String> = fillable_idents.iter().map(|i| i.to_string()).collect();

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
    // `set_columns` converts every value before assigning any (all-or-nothing).
    let temps: Vec<Ident> = columns
        .iter()
        .map(|i| format_ident!("__new_{}", i))
        .collect();
    let temp_decls = temps
        .iter()
        .zip(&column_types)
        .map(|(t, ty)| quote! { let mut #t: ::core::option::Option<#ty> = None; });
    let temp_sets = temps.iter().zip(&col_names).map(|(t, n)| {
        quote! { #n => { #t = ::core::option::Option::Some(::laxus::db::FromValue::from_value(value)?); } }
    });
    let temp_assigns = temps
        .iter()
        .zip(&columns)
        .map(|(t, i)| quote! { if let ::core::option::Option::Some(v) = #t { self.#i = v; } });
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

            fn set_columns(&mut self, values: ::std::vec::Vec<(&str, ::laxus::db::Value)>) -> ::laxus::Result<()> {
                #(#temp_decls)*
                for (column, value) in values {
                    match column {
                        #(#temp_sets)*
                        other => return ::core::result::Result::Err(::laxus::Error::msg(
                            ::std::format!("model `{}` has no column `{}`", ::core::stringify!(#name), other))),
                    }
                }
                #(#temp_assigns)*
                ::core::result::Result::Ok(())
            }
        }
    })
}

/// A parsed rule; the ident is kept so errors point at the rule itself.
enum Rule {
    Flag(Ident),
    Value(Ident, Expr),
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
            other => Err(syn::Error::new_spanned(
                other,
                "LAX1103: expected a string literal",
            )),
        },
        other => Err(syn::Error::new_spanned(
            other,
            "LAX1103: expected a string literal",
        )),
    }
}

/// Code for one rule (`None` for `required`, which is handled separately).
fn rule_check(rule: &Rule, field: &str) -> syn::Result<Option<TokenStream2>> {
    let unknown = |rule: &Ident| {
        syn::Error::new_spanned(rule, format!("LAX1101: unknown validation rule `{rule}`"))
    };
    let check = match rule {
        Rule::Flag(rule) => match rule.to_string().as_str() {
            "required" => return Ok(None),
            "email" | "url" | "numeric" | "integer" | "alpha" | "alpha_num" | "alpha_dash"
            | "accepted" | "date" | "file" | "image" => {
                quote! { rules::#rule(__v) }
            }
            "confirmed" => quote! { rules::confirmed(__v, __ctx, #field) },
            _ => return Err(unknown(rule)),
        },
        Rule::Value(rule, e) => match rule.to_string().as_str() {
            "min" | "max" => quote! { rules::#rule(__v, (#e) as f64) },
            "in_list" | "not_in" | "regex" | "mimes" | "mimetypes" => {
                let s = lit_str(e)?;
                quote! { rules::#rule(__v, #s) }
            }
            "same" => {
                let s = lit_str(e)?;
                quote! { rules::same(__v, __ctx, #s) }
            }
            "unique" | "exists" => {
                let s = lit_str(e)?;
                quote! { rules::#rule(__v, __ctx, #s, #field).await }
            }
            "custom" => quote! {
                (#e)(__v).map_err(::laxus::validation::Failure::message)
            },
            _ => return Err(unknown(rule)),
        },
    };
    Ok(Some(check))
}

fn validate_impl(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let name = &input.ident;
    let mut blocks = vec![];
    for f in named_fields(input)? {
        let Some(ident) = f.ident.clone() else {
            return Err(syn::Error::new_spanned(
                f,
                "LAX1001: expected a named field",
            ));
        };
        let field = ident.to_string().trim_start_matches("r#").to_string();
        let mut rules: Vec<Rule> = vec![];
        for attr in f.attrs.iter().filter(|a| a.path().is_ident("validate")) {
            attr.parse_nested_meta(|meta| {
                let key = meta
                    .path
                    .get_ident()
                    .cloned()
                    .ok_or_else(|| meta.error("LAX1102: expected a rule name"))?;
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
            let Some(check) = rule_check(rule, &field)? else {
                continue;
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
