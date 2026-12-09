//! A limit's name, as messages and logs show it.

use core::fmt::{self, Write as _};

use super::Limit;

/// A limit's name in messages and logs: its own in snake case, such as `queue_depth`.
impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut snake = Snake {
            out: f,
            first: true,
        };
        write!(snake, "{self:?}")
    }
}

/// Writes `CamelCase` as `camel_case`.
struct Snake<'a, 'b> {
    out: &'a mut fmt::Formatter<'b>,
    first: bool,
}

impl fmt::Write for Snake<'_, '_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for c in text.chars() {
            if c.is_ascii_uppercase() && !self.first {
                self.out.write_char('_')?;
            }
            self.first = false;
            self.out.write_char(c.to_ascii_lowercase())?;
        }
        Ok(())
    }
}
