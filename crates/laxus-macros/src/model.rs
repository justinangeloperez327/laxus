//! `#[derive(Model)]`: parsing, checks (LAX1001–LAX1015) and code generation.

#[allow(unused_imports)]
use super::*;

/// Struct-level `#[model(...)]` settings.
pub(super) struct ModelAttrs {
    table: String,
    pk: String,
    timestamps: bool,
    soft_deletes: bool,
    fillable_idents: Vec<Ident>,
}

/// The struct's fields, split into columns and `#[model(skip)]` fields.
pub(super) struct ModelColumns {
    columns: Vec<Ident>,
    column_types: Vec<syn::Type>,
    col_names: Vec<String>,
    skipped: Vec<Ident>,
}

pub(super) fn parse_model_attrs(input: &DeriveInput) -> syn::Result<ModelAttrs> {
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

pub(super) fn collect_columns(input: &DeriveInput) -> syn::Result<ModelColumns> {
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
pub(super) fn check_model(
    name: &Ident,
    attrs: &ModelAttrs,
    cols: &ModelColumns,
) -> syn::Result<()> {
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

pub(super) fn model_impl(input: &DeriveInput) -> syn::Result<TokenStream2> {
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
