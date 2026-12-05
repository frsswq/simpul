//! Declarative command metadata registry for menus, shortcuts, and future command palettes.

/// Static descriptor for a registered editor command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub category: &'static str,
    pub shortcut: Option<&'static str>,
}

/// Ordered registry of unique commands.
#[derive(Clone, Debug, Default)]
pub struct CommandRegistry {
    commands: Vec<CommandSpec>,
}

impl CommandRegistry {
    /// Create an empty command registry.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            commands: Vec::new(),
        }
    }

    /// Register a command if its `id` is not already present.
    ///
    /// Returns `true` when inserted and `false` if a duplicate `id` was ignored.
    pub fn register(&mut self, spec: CommandSpec) -> bool {
        if self.commands.iter().any(|existing| existing.id == spec.id) {
            return false;
        }
        self.commands.push(spec);
        true
    }

    /// Look up a command by its stable identifier.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&CommandSpec> {
        self.commands.iter().find(|spec| spec.id == id)
    }

    /// All registered commands in registration order.
    #[must_use]
    pub fn all(&self) -> &[CommandSpec] {
        &self.commands
    }
}
