//! Discovery of state enums and shared token helpers.

use std::collections::BTreeMap;

use quote::ToTokens;
use syn::visit::{self, Visit};
use syn::{Expr, ExprLit, Fields, ItemEnum, Lit, Meta};

use crate::model::{EnumInfo, Variant};

/// Repository naming rule: an enum is a state machine candidate when its name ends
/// with `State` or `Mode`.
pub(crate) fn is_state_enum_name(name: &str) -> bool {
    name.len() > 4 && (name.ends_with("State") || name.ends_with("Mode"))
}

/// Collect state enum declarations from one parsed file into `out`.
pub(crate) fn collect_enums(
    file: &syn::File,
    rel: &str,
    order: &mut usize,
    out: &mut BTreeMap<String, EnumInfo>,
) -> Result<(), String> {
    let mut collector = Collector {
        rel,
        order,
        out,
        error: None,
    };
    collector.visit_file(file);
    collector.error.map_or(Ok(()), Err)
}

struct Collector<'a> {
    rel: &'a str,
    order: &'a mut usize,
    out: &'a mut BTreeMap<String, EnumInfo>,
    error: Option<String>,
}

impl<'ast> Visit<'ast> for Collector<'_> {
    fn visit_item_enum(&mut self, item: &'ast ItemEnum) {
        let name = item.ident.to_string();
        if is_state_enum_name(&name) {
            if let Some(existing) = self.out.get(&name) {
                self.error = Some(format!(
                    "state enum `{name}` is declared in both {} and {}; rename one",
                    existing.file, self.rel
                ));
            } else {
                let info = enum_info(item, name.clone(), self.rel, *self.order);
                *self.order += 1;
                self.out.insert(name, info);
            }
        }
        visit::visit_item_enum(self, item);
    }
}

fn enum_info(item: &ItemEnum, name: String, rel: &str, order: usize) -> EnumInfo {
    let mut default = None;
    let variants = item
        .variants
        .iter()
        .map(|v| {
            if v.attrs.iter().any(|a| a.path().is_ident("default")) {
                default = Some(v.ident.to_string());
            }
            let fields = match &v.fields {
                Fields::Named(named) => named
                    .named
                    .iter()
                    .filter_map(|f| f.ident.as_ref().map(ToString::to_string))
                    .collect::<Vec<_>>()
                    .join(", "),
                Fields::Unnamed(unnamed) => unnamed
                    .unnamed
                    .iter()
                    .map(|f| {
                        tidy(&f.ty.to_token_stream().to_string())
                            .replace(" < ", "<")
                            .replace(" >", ">")
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
                Fields::Unit => String::new(),
            };
            Variant {
                name: v.ident.to_string(),
                fields,
            }
        })
        .collect();
    EnumInfo {
        name,
        file: rel.to_owned(),
        order,
        doc: first_doc_line(&item.attrs),
        variants,
        default,
    }
}

fn first_doc_line(attrs: &[syn::Attribute]) -> String {
    let mut lines = Vec::new();
    for attr in attrs {
        if let Meta::NameValue(nv) = &attr.meta
            && nv.path.is_ident("doc")
            && let Expr::Lit(ExprLit {
                lit: Lit::Str(s), ..
            }) = &nv.value
        {
            let line = s.value().trim().to_owned();
            if line.is_empty() {
                break;
            }
            lines.push(line);
        }
    }
    lines.join(" ")
}

/// Make `quote` output read like source code.
pub(crate) fn tidy(tokens: &str) -> String {
    let mut s = tokens.to_owned();
    for (from, to) in [
        (" :: ", "::"),
        (":: ", "::"),
        (" . ", "."),
        (" ,", ","),
        ("( ", "("),
        (" )", ")"),
        (" (", "("),
        ("& ", "&"),
        ("! ", "!"),
        ("* self", "self"),
    ] {
        s = s.replace(from, to);
    }
    // Unary dereference: `* x` at the start or after an operator or open paren.
    for prefix in ["(", "== ", "!= ", "&& ", "|| ", "= "] {
        s = s.replace(&format!("{prefix}* "), &format!("{prefix}*"));
    }
    if let Some(rest) = s.strip_prefix("* ") {
        s = format!("*{rest}");
    }
    s
}
