//! `#[derive(Validate)]`: rule parsing and code generation.

#[allow(unused_imports)]
use super::*;

/// A parsed rule; the ident is kept so errors point at the rule itself.
pub(super) enum Rule {
    Flag(Ident),
    Value(Ident, Expr),
    /// `each(...)`: rules applied to every item of a `Vec`.
    Each(Vec<Rule>),
}

impl Rule {
    fn is(&self, name: &str) -> bool {
        matches!(self, Rule::Flag(k) if k == name)
    }
}

pub(super) fn lit_str(e: &Expr) -> syn::Result<String> {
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

/// Parses one entry of `#[validate(...)]` (recursing into `each(...)`).
pub(super) fn parse_rule(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<Rule> {
    let key = meta
        .path
        .get_ident()
        .cloned()
        .ok_or_else(|| meta.error("LAX1102: expected a rule name"))?;
    if key == "each" {
        let mut inner = vec![];
        meta.parse_nested_meta(|m| {
            inner.push(parse_rule(&m)?);
            Ok(())
        })?;
        return Ok(Rule::Each(inner));
    }
    if meta.input.peek(syn::Token![=]) {
        return Ok(Rule::Value(key, meta.value()?.parse()?));
    }
    if meta.input.peek(syn::token::Paren) {
        let content;
        syn::parenthesized!(content in meta.input);
        return Ok(Rule::Value(key, content.parse()?));
    }
    Ok(Rule::Flag(key))
}

/// Code for one value rule (`None` for `required`, `nested` and `each`,
/// which are handled by `field_block`).
pub(super) fn rule_check(rule: &Rule, field: &str) -> syn::Result<Option<TokenStream2>> {
    let unknown = |rule: &Ident| {
        syn::Error::new_spanned(rule, format!("LAX1101: unknown validation rule `{rule}`"))
    };
    let check = match rule {
        Rule::Each(_) => return Ok(None),
        Rule::Flag(rule) => match rule.to_string().as_str() {
            "required" | "nested" => return Ok(None),
            "email" | "url" | "numeric" | "integer" | "alpha" | "alpha_num" | "alpha_dash"
            | "accepted" | "date" | "file" | "image" => quote! { rules::#rule(__v) },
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
            "custom" => quote! { (#e)(__v).map_err(::laxus::validation::Failure::message) },
            _ => return Err(unknown(rule)),
        },
    };
    Ok(Some(check))
}

/// Validation code for the value bound to `__v`, reporting errors under `key`
/// (an expression producing the error key). `depth` keeps loop variables unique.
pub(super) fn field_block(
    rules: &[Rule],
    field: &str,
    key: &TokenStream2,
    depth: usize,
) -> syn::Result<TokenStream2> {
    let mut checks = vec![];
    for rule in rules {
        if let Some(check) = rule_check(rule, field)? {
            checks.push(quote! {
                if let ::core::result::Result::Err(__f) = #check {
                    __errors.add(#key, __ctx.message(&__f, #field));
                }
            });
        }
    }
    let mut after = vec![];
    if rules.iter().any(|r| r.is("nested")) {
        after.push(quote! {
            if let ::core::result::Result::Err(__nested) = ::laxus::validation::Validate::validate(__v, __ctx).await {
                for (__k, __msgs) in __nested.0 {
                    for __m in __msgs {
                        __errors.add(::std::format!("{}.{}", #key, __k), __m);
                    }
                }
            }
        });
    }
    for rule in rules {
        if let Rule::Each(inner) = rule {
            let item_key = format_ident!("__key{}", depth);
            let inner_key = quote! { ::core::clone::Clone::clone(&#item_key) };
            let inner_block = field_block(inner, field, &inner_key, depth + 1)?;
            after.push(quote! {
                for (__i, __item) in __v.iter().enumerate() {
                    let #item_key = ::std::format!("{}.{}", #key, __i);
                    let __v = __item;
                    #inner_block
                }
            });
        }
    }
    let required = rules.iter().any(|r| r.is("required"));
    if checks.is_empty() && !required {
        // `nested`/`each` only: no presence check (structs aren't `RuleValue`s).
        return Ok(quote! { #(#after)* });
    }
    let missing = if required {
        quote! { __errors.add(#key, __ctx.message(&::laxus::validation::Failure::new("required"), #field)); }
    } else {
        quote! {}
    };
    Ok(quote! {
        if !::laxus::validation::RuleValue::present(__v) {
            #missing
        } else {
            #(#checks)*
            #(#after)*
        }
    })
}

pub(super) fn validate_impl(input: &DeriveInput) -> syn::Result<TokenStream2> {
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
                rules.push(parse_rule(&meta)?);
                Ok(())
            })?;
        }
        if rules.is_empty() {
            continue;
        }
        let key = quote! { #field };
        let body = field_block(&rules, &field, &key, 0)?;
        blocks.push(quote! {
            {
                let __v = &self.#ident;
                #body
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
