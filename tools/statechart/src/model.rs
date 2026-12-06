//! Data model shared by the extractor and the Markdown renderer.

use std::collections::BTreeSet;

/// One variant of a state enum with a short description of its payload.
#[derive(Debug, Clone)]
pub(crate) struct Variant {
    pub name: String,
    pub fields: String,
}

/// A state enum discovered in the source tree.
#[derive(Debug, Clone)]
pub(crate) struct EnumInfo {
    pub name: String,
    pub file: String,
    pub order: usize,
    pub doc: String,
    pub variants: Vec<Variant>,
    pub default: Option<String>,
}

impl EnumInfo {
    pub(crate) fn has_variant(&self, name: &str) -> bool {
        self.variants.iter().any(|v| v.name == name)
    }

    pub(crate) fn variant_names(&self) -> BTreeSet<String> {
        self.variants.iter().map(|v| v.name.clone()).collect()
    }
}

/// Source states of a transition.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Source {
    /// No pattern in the code restricts the source state.
    Any,
    /// The code restricts the source state to these variants.
    Only(BTreeSet<String>),
}

/// One assignment of a state variant found in the source.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Transition {
    pub enum_name: String,
    pub source: Source,
    pub target: String,
    pub trigger: String,
    pub guards: Vec<String>,
    pub effects: Vec<String>,
    pub file: String,
}
