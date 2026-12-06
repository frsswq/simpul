//! Extraction of state transitions from assignments of state enum variants.
//!
//! The extractor records every place that writes a variant of a known state enum:
//! `x = E::V`, `*self = Self::V`, `slots.insert(&SLOT, E::V)`, `obj.set_x(E::V)`, and
//! `std::mem::replace(&mut x, E::V)`. The source state comes from the enclosing `match`
//! arms, `if let`, `matches!`, `==`/`!=` comparisons, and `let ... else` patterns.
//! Inside the enum's own `impl`, the extractor also records the triggering `*Event`
//! variant, the guards on the path, and the `*Effect` variants emitted in the same block.

use std::collections::{BTreeMap, BTreeSet};

use quote::ToTokens;
use syn::parse::{ParseStream, Parser};
use syn::visit::{self, Visit};
use syn::{BinOp, Expr, Pat, Path, Stmt, Token};

use crate::enums::tidy;
use crate::model::{EnumInfo, Source, Transition};

#[derive(Debug, Clone)]
enum Scope {
    State {
        enum_name: String,
        variants: BTreeSet<String>,
    },
    Event(String),
    Guard(String),
}

/// Extract all transitions from one parsed file.
pub(crate) fn extract(
    file: &syn::File,
    rel: &str,
    enums: &BTreeMap<String, EnumInfo>,
) -> Vec<Transition> {
    let mut extractor = Extractor {
        enums,
        rel,
        impl_self: None,
        fn_name: None,
        scopes: Vec::new(),
        rest: Vec::new(),
        bindings: Vec::new(),
        out: Vec::new(),
    };
    extractor.visit_file(file);
    extractor.out
}

struct Extractor<'a, 'ast> {
    enums: &'a BTreeMap<String, EnumInfo>,
    rel: &'a str,
    impl_self: Option<String>,
    fn_name: Option<String>,
    scopes: Vec<Scope>,
    rest: Vec<&'ast [Stmt]>,
    bindings: Vec<(String, (String, String))>,
    out: Vec<Transition>,
}

impl<'ast> Extractor<'_, 'ast> {
    /// Resolve the last two path segments to `(enum, variant)`, with `Self` mapped to the impl type.
    fn raw_variant(&self, path: &Path) -> Option<(String, String)> {
        let n = path.segments.len();
        if n < 2 {
            return None;
        }
        let owner = path.segments[n - 2].ident.to_string();
        let variant = path.segments[n - 1].ident.to_string();
        let owner = if owner == "Self" {
            self.impl_self.clone()?
        } else {
            owner
        };
        Some((owner, variant))
    }

    fn state_variant(&self, path: &Path) -> Option<(String, String)> {
        let (owner, variant) = self.raw_variant(path)?;
        let info = self.enums.get(&owner)?;
        info.has_variant(&variant).then_some((owner, variant))
    }

    fn expr_variant(&self, expr: &Expr) -> Option<(String, String)> {
        match expr {
            Expr::Path(p) => self.state_variant(&p.path).or_else(|| {
                let ident = p.path.get_ident()?.to_string();
                self.bindings
                    .iter()
                    .rev()
                    .find(|(name, _)| *name == ident)
                    .map(|(_, v)| v.clone())
            }),
            Expr::Struct(s) => self.state_variant(&s.path),
            Expr::Call(c) => match &*c.func {
                Expr::Path(p) => self.state_variant(&p.path),
                _ => None,
            },
            Expr::Paren(p) => self.expr_variant(&p.expr),
            _ => None,
        }
    }

    /// A payload-free variant path; only these make `==` and `!=` a pure variant test.
    fn unit_variant(&self, expr: &Expr) -> Option<(String, String)> {
        let Expr::Path(p) = expr else {
            return None;
        };
        let (owner, variant) = self.state_variant(&p.path)?;
        let info = self.enums.get(&owner)?;
        info.variants
            .iter()
            .any(|v| v.name == variant && v.fields.is_empty())
            .then_some((owner, variant))
    }

    /// Variant paths named by a pattern; `None` when any alternative binds or ignores the value.
    fn pat_paths<'p>(pat: &'p Pat, out: &mut Vec<&'p Path>) -> bool {
        match pat {
            Pat::Path(p) => {
                out.push(&p.path);
                true
            }
            Pat::Struct(s) => {
                out.push(&s.path);
                true
            }
            Pat::TupleStruct(t) => {
                out.push(&t.path);
                true
            }
            Pat::Or(or) => or.cases.iter().all(|c| Self::pat_paths(c, out)),
            Pat::Reference(r) => Self::pat_paths(&r.pat, out),
            Pat::Paren(p) => Self::pat_paths(&p.pat, out),
            Pat::Ident(i) => i
                .subpat
                .as_ref()
                .is_some_and(|(_, sub)| Self::pat_paths(sub, out)),
            _ => false,
        }
    }

    fn pat_scope(&self, pat: &Pat) -> Option<Scope> {
        let mut paths = Vec::new();
        if !Self::pat_paths(pat, &mut paths) || paths.is_empty() {
            return None;
        }
        let resolved: Vec<(String, String)> =
            paths.iter().filter_map(|p| self.raw_variant(p)).collect();
        let (owner, _) = resolved.first()?;
        if resolved.len() != paths.len() || resolved.iter().any(|(o, _)| o != owner) {
            return None;
        }
        if let Some(info) = self.enums.get(owner) {
            let variants: BTreeSet<String> = resolved.iter().map(|(_, v)| v.clone()).collect();
            if variants.iter().all(|v| info.has_variant(v)) {
                return Some(Scope::State {
                    enum_name: owner.clone(),
                    variants,
                });
            }
            return None;
        }
        if owner.ends_with("Event") {
            let names: Vec<&str> = resolved.iter().map(|(_, v)| v.as_str()).collect();
            return Some(Scope::Event(names.join(" | ")));
        }
        None
    }

    fn complement(&self, scope: &Scope) -> Option<Scope> {
        let Scope::State {
            enum_name,
            variants,
        } = scope
        else {
            return None;
        };
        let info = self.enums.get(enum_name)?;
        let rest: BTreeSet<String> = info.variant_names().difference(variants).cloned().collect();
        Some(Scope::State {
            enum_name: enum_name.clone(),
            variants: rest,
        })
    }

    /// Scopes valid in the `then` branch, and the scopes valid in the `else` branch.
    fn analyze_cond(&self, cond: &Expr) -> (Vec<Scope>, Vec<Scope>) {
        let mut parts = Vec::new();
        flatten_and(cond, &mut parts);
        let mut then_scopes = Vec::new();
        let mut single_else = Vec::new();
        for part in &parts {
            let (then_part, else_part) = self.cond_part(part);
            then_scopes.extend(then_part);
            single_else = else_part;
        }
        if parts.len() != 1 {
            single_else = Vec::new();
        }
        (then_scopes, single_else)
    }

    fn cond_part(&self, part: &Expr) -> (Vec<Scope>, Vec<Scope>) {
        match part {
            Expr::Let(l) => match self.pat_scope(&l.pat) {
                Some(scope) => {
                    let negated = self.complement(&scope).into_iter().collect();
                    (vec![scope], negated)
                }
                None => (Vec::new(), Vec::new()),
            },
            Expr::Paren(p) => self.cond_part(&p.expr),
            Expr::Macro(m) if m.mac.path.is_ident("matches") => {
                let Ok((pat, guard)) = parse_matches.parse2(m.mac.tokens.clone()) else {
                    return (vec![Scope::Guard(expr_text(part))], Vec::new());
                };
                let Some(scope) = self.pat_scope(&pat) else {
                    return (vec![Scope::Guard(expr_text(part))], Vec::new());
                };
                let negated = if guard.is_none() {
                    self.complement(&scope).into_iter().collect()
                } else {
                    Vec::new()
                };
                let mut then_scopes = vec![scope];
                if let Some(g) = guard {
                    then_scopes.push(Scope::Guard(expr_text(&g)));
                }
                (then_scopes, negated)
            }
            Expr::Binary(b) if matches!(b.op, BinOp::Eq(_) | BinOp::Ne(_)) => {
                let hit = self
                    .unit_variant(&b.right)
                    .or_else(|| self.unit_variant(&b.left));
                if let Some((enum_name, variant)) = hit {
                    let eq = Scope::State {
                        enum_name,
                        variants: BTreeSet::from([variant]),
                    };
                    let ne = self.complement(&eq);
                    let (then_s, else_s) = if matches!(b.op, BinOp::Eq(_)) {
                        (Some(eq), ne)
                    } else {
                        (ne, Some(eq))
                    };
                    (then_s.into_iter().collect(), else_s.into_iter().collect())
                } else {
                    guard_pair(part)
                }
            }
            _ => guard_pair(part),
        }
    }

    fn record(&mut self, expr: &Expr) {
        for (enum_name, target, extra_guard) in self.targets(expr) {
            self.push_transition(enum_name, target, extra_guard);
        }
    }

    fn targets(&self, expr: &Expr) -> Vec<(String, String, Option<String>)> {
        if let Some((e, v)) = self.expr_variant(expr) {
            return vec![(e, v, None)];
        }
        match expr {
            Expr::If(i) => {
                let cond = expr_text(&i.cond);
                let mut out: Vec<_> = i
                    .then_branch
                    .stmts
                    .last()
                    .and_then(|s| match s {
                        Stmt::Expr(e, None) => Some(self.targets(e)),
                        _ => None,
                    })
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(e, v, _)| (e, v, Some(cond.clone())))
                    .collect();
                if let Some((_, other)) = &i.else_branch {
                    out.extend(
                        self.targets(other)
                            .into_iter()
                            .map(|(e, v, _)| (e, v, Some(negate(&cond)))),
                    );
                }
                out
            }
            Expr::Block(b) => match b.block.stmts.last() {
                Some(Stmt::Expr(e, None)) => self.targets(e),
                _ => Vec::new(),
            },
            Expr::Paren(p) => self.targets(&p.expr),
            _ => Vec::new(),
        }
    }

    fn push_transition(&mut self, enum_name: String, target: String, extra_guard: Option<String>) {
        let pure = self.impl_self.as_deref() == Some(enum_name.as_str());
        let mut source: Option<BTreeSet<String>> = None;
        let mut trigger = None;
        let mut guards = Vec::new();
        for scope in &self.scopes {
            match scope {
                Scope::State {
                    enum_name: e,
                    variants,
                } if *e == enum_name => {
                    source = Some(match source {
                        Some(prev) => prev.intersection(variants).cloned().collect(),
                        None => variants.clone(),
                    });
                }
                Scope::Event(name) => trigger = Some(name.clone()),
                Scope::Guard(g) if pure => guards.push(g.clone()),
                Scope::State { .. } | Scope::Guard(_) => {}
            }
        }
        if pure && let Some(g) = extra_guard {
            guards.push(g);
        }
        let effects = if pure {
            self.rest.last().map_or_default(|r| collect_effects(r))
        } else {
            Vec::new()
        };
        let trigger = trigger
            .or_else(|| self.fn_name.clone())
            .unwrap_or_else(|| "(static)".to_owned());
        self.out.push(Transition {
            enum_name,
            source: source.map_or(Source::Any, Source::Only),
            target,
            trigger,
            guards,
            effects,
            file: self.rel.to_owned(),
        });
    }

    /// The default variant when `expr` is `std::mem::take(self)` inside a state enum's `impl`.
    fn take_self_default(&self, expr: &Expr) -> Option<(String, String)> {
        let Expr::Call(call) = expr else {
            return None;
        };
        let Expr::Path(func) = &*call.func else {
            return None;
        };
        let is_take = func.path.segments.last().is_some_and(|s| s.ident == "take");
        let on_self = call.args.len() == 1
            && call
                .args
                .first()
                .is_some_and(|a| matches!(a, Expr::Path(p) if p.path.is_ident("self")));
        if !is_take || !on_self {
            return None;
        }
        let enum_name = self.impl_self.clone()?;
        let default = self.enums.get(&enum_name)?.default.clone()?;
        Some((enum_name, default))
    }

    fn enter_fn(&mut self, name: String) -> (Option<String>, Vec<Scope>, Vec<&'ast [Stmt]>) {
        (
            self.fn_name.replace(name),
            std::mem::take(&mut self.scopes),
            std::mem::take(&mut self.rest),
        )
    }

    fn leave_fn(&mut self, saved: (Option<String>, Vec<Scope>, Vec<&'ast [Stmt]>)) {
        self.fn_name = saved.0;
        self.scopes = saved.1;
        self.rest = saved.2;
    }
}

impl<'ast> Visit<'ast> for Extractor<'_, 'ast> {
    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        let self_name = match &*item.self_ty {
            syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
            _ => None,
        }
        .filter(|n| self.enums.contains_key(n));
        let saved = std::mem::replace(&mut self.impl_self, self_name);
        visit::visit_item_impl(self, item);
        self.impl_self = saved;
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        let saved = self.enter_fn(item.sig.ident.to_string());
        visit::visit_impl_item_fn(self, item);
        self.leave_fn(saved);
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        let saved = self.enter_fn(item.sig.ident.to_string());
        visit::visit_item_fn(self, item);
        self.leave_fn(saved);
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        let mark = self.scopes.len();
        let binding_mark = self.bindings.len();
        for (i, stmt) in block.stmts.iter().enumerate() {
            self.rest.push(&block.stmts[i + 1..]);
            self.visit_stmt(stmt);
            self.rest.pop();
            if let Stmt::Local(local) = stmt
                && let Pat::Ident(ident) = &local.pat
                && let Some(init) = &local.init
                && let Some(value) = self.expr_variant(&init.expr)
            {
                self.bindings.push((ident.ident.to_string(), value));
            }
            if let Stmt::Local(local) = stmt
                && local
                    .init
                    .as_ref()
                    .is_some_and(|init| init.diverge.is_some())
                && let Some(scope) = self.pat_scope(&local.pat)
            {
                self.scopes.push(scope);
            }
        }
        self.scopes.truncate(mark);
        self.bindings.truncate(binding_mark);
    }

    fn visit_expr_match(&mut self, m: &'ast syn::ExprMatch) {
        self.visit_expr(&m.expr);
        let take_default = self.take_self_default(&m.expr);
        let mut covered: Option<Scope> = None;
        for arm in &m.arms {
            let mark = self.scopes.len();
            match self.pat_scope(&arm.pat) {
                Some(scope) => {
                    // `match std::mem::take(self)` moves the state to its default; an arm that
                    // does not assign `self` again keeps that default.
                    if let Some((enum_name, default)) = &take_default
                        && matches!(&scope, Scope::State { enum_name: e, .. } if e == enum_name)
                        && !assigns_self(&arm.body)
                    {
                        self.scopes.push(scope.clone());
                        if let Some((_, guard)) = &arm.guard {
                            self.scopes.push(Scope::Guard(expr_text(guard)));
                        }
                        self.push_transition(enum_name.clone(), default.clone(), None);
                        if let Some(last) = self.out.last_mut() {
                            last.effects =
                                collect_effects(&[Stmt::Expr((*arm.body).clone(), None)]);
                        }
                        self.scopes.truncate(mark);
                    }
                    if arm.guard.is_none()
                        && let Scope::State {
                            enum_name,
                            variants,
                        } = &scope
                    {
                        let merged = match covered.take() {
                            Some(Scope::State {
                                enum_name: e,
                                variants: mut prev,
                            }) if e == *enum_name => {
                                prev.extend(variants.iter().cloned());
                                prev
                            }
                            _ => variants.clone(),
                        };
                        covered = Some(Scope::State {
                            enum_name: enum_name.clone(),
                            variants: merged,
                        });
                    }
                    self.scopes.push(scope);
                }
                None => {
                    if let Some(rest) = covered.as_ref().and_then(|c| self.complement(c)) {
                        self.scopes.push(rest);
                    }
                }
            }
            if let Some((_, guard)) = &arm.guard {
                self.scopes.push(Scope::Guard(expr_text(guard)));
            }
            self.visit_expr(&arm.body);
            self.scopes.truncate(mark);
        }
    }

    fn visit_expr_if(&mut self, i: &'ast syn::ExprIf) {
        let (then_scopes, else_scopes) = self.analyze_cond(&i.cond);
        let mark = self.scopes.len();
        self.scopes.extend(then_scopes);
        self.visit_block(&i.then_branch);
        self.scopes.truncate(mark);
        if let Some((_, other)) = &i.else_branch {
            self.scopes.extend(else_scopes);
            self.visit_expr(other);
            self.scopes.truncate(mark);
        }
    }

    fn visit_expr_assign(&mut self, a: &'ast syn::ExprAssign) {
        self.record(&a.right);
        visit::visit_expr_assign(self, a);
    }

    fn visit_expr_method_call(&mut self, c: &'ast syn::ExprMethodCall) {
        let method = c.method.to_string();
        if matches!(method.as_str(), "insert" | "set" | "replace") || method.starts_with("set_") {
            for arg in &c.args {
                self.record(arg);
            }
        }
        visit::visit_expr_method_call(self, c);
    }

    fn visit_expr_call(&mut self, c: &'ast syn::ExprCall) {
        if let Expr::Path(p) = &*c.func
            && p.path.segments.last().is_some_and(|s| s.ident == "replace")
            && c.args.len() == 2
            && let Some(value) = c.args.iter().nth(1)
        {
            self.record(value);
        }
        visit::visit_expr_call(self, c);
    }
}

/// Whether `expr` contains an assignment to `self` or `*self`.
fn assigns_self(expr: &Expr) -> bool {
    struct Finder(bool);
    impl<'ast> Visit<'ast> for Finder {
        fn visit_expr_assign(&mut self, a: &'ast syn::ExprAssign) {
            let target = match &*a.left {
                Expr::Unary(u) => &*u.expr,
                other => other,
            };
            if matches!(target, Expr::Path(p) if p.path.is_ident("self")) {
                self.0 = true;
            }
            visit::visit_expr_assign(self, a);
        }
    }
    let mut finder = Finder(false);
    finder.visit_expr(expr);
    finder.0
}

fn parse_matches(input: ParseStream) -> syn::Result<(Pat, Option<Expr>)> {
    let _scrutinee: Expr = input.parse()?;
    input.parse::<Token![,]>()?;
    let pat = Pat::parse_multi_with_leading_vert(input)?;
    let guard = if input.peek(Token![if]) {
        input.parse::<Token![if]>()?;
        Some(input.parse::<Expr>()?)
    } else {
        None
    };
    if input.peek(Token![,]) {
        input.parse::<Token![,]>()?;
    }
    Ok((pat, guard))
}

fn flatten_and<'e>(expr: &'e Expr, out: &mut Vec<&'e Expr>) {
    match expr {
        Expr::Binary(b) if matches!(b.op, BinOp::And(_)) => {
            flatten_and(&b.left, out);
            flatten_and(&b.right, out);
        }
        _ => out.push(expr),
    }
}

fn guard_pair(part: &Expr) -> (Vec<Scope>, Vec<Scope>) {
    let text = expr_text(part);
    let negated = negate(&text);
    (vec![Scope::Guard(text)], vec![Scope::Guard(negated)])
}

fn expr_text(expr: &Expr) -> String {
    tidy(&expr.to_token_stream().to_string())
}

fn negate(text: &str) -> String {
    match text.strip_prefix('!') {
        Some(inner) if !inner.contains(' ') => inner.to_owned(),
        _ => format!("not ({text})"),
    }
}

/// Names of `*Effect` variants that the remaining statements of a block emit.
fn collect_effects(stmts: &[Stmt]) -> Vec<String> {
    struct Effects(BTreeSet<String>);
    impl<'ast> Visit<'ast> for Effects {
        fn visit_path(&mut self, path: &'ast Path) {
            let n = path.segments.len();
            if n >= 2 && path.segments[n - 2].ident.to_string().ends_with("Effect") {
                self.0.insert(path.segments[n - 1].ident.to_string());
            }
            visit::visit_path(self, path);
        }
    }
    let mut found = Effects(BTreeSet::new());
    for stmt in stmts {
        found.visit_stmt(stmt);
    }
    found.0.into_iter().collect()
}
