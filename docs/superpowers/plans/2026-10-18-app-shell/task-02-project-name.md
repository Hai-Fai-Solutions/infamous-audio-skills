# Task 2 — `ProjectName`

> Task 2 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** 1, 16 · **Shared files (append conflicts possible):** domain/src/lib.rs

A project name becomes a folder name (`<name>.infamous`), so it is validated in the domain once and
carried as a type. Rules (ported from v0.11.0's `is_valid_project_name`, widened from ASCII to Unicode
letters and digits because the users are not all English-speaking): 1–100 characters (counted in
characters, not bytes, so a 100-character accented or CJK name is valid); letters and
digits of any script, space, `-`, `_`, `(`, `)`; no leading or trailing space; nothing else (so no
path separators, dots, control characters or reserved device names that need dots).

> The code snippets below are `rustfmt`-formatted, so they match the shipped code verbatim
> (the plan file and the code are kept in step, as `shared-constraints.md` requires).

**Files:**
- Create: `crates/domain/src/project_name.rs`
- Modify: `crates/domain/src/lib.rs`

**Interfaces:**
- Consumes: nothing.
- Produces (`infamous_domain`):
  - `ProjectName` — `Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord`;
    `ProjectName::MAX_LEN: usize = 100`; `ProjectName::new(&str) -> Result<Self, ProjectNameError>`;
    `ProjectName::untitled() -> Self` (the name `Untitled`); `as_str(&self) -> &str`;
    `folder_name(&self) -> String` (`"<name>.infamous"`).
  - `ProjectNameError::{Empty, TooLong { len: usize }, InvalidChar(char), EdgeSpace}` (`thiserror`).

- [ ] **Step 1: Write the failing tests**

Create `crates/domain/src/project_name.rs` with only this test module, and add `mod project_name;`
plus `pub use project_name::{ProjectName, ProjectNameError};` to `lib.rs`.

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_names_are_accepted() {
        for name in ["MySong", "my song 2", "Straße (live)", "歌-1", "a_b-c"] {
            assert_eq!(ProjectName::new(name).unwrap().as_str(), name);
        }
    }

    #[test]
    fn the_folder_name_adds_the_extension() {
        assert_eq!(
            ProjectName::new("MySong").unwrap().folder_name(),
            "MySong.infamous"
        );
    }

    #[test]
    fn empty_and_overlong_names_are_rejected() {
        assert_eq!(ProjectName::new(""), Err(ProjectNameError::Empty));
        let long = "a".repeat(101);
        assert_eq!(
            ProjectName::new(&long),
            Err(ProjectNameError::TooLong { len: 101 })
        );
        assert!(ProjectName::new(&"a".repeat(100)).is_ok());
    }

    #[test]
    fn the_length_is_measured_in_characters_not_bytes() {
        // "é" is two bytes, so a byte-length rule would reject a 100-character name.
        let hundred = "é".repeat(100);
        assert_eq!(hundred.chars().count(), 100);
        assert_eq!(hundred.len(), 200);
        assert_eq!(ProjectName::new(&hundred).unwrap().as_str(), hundred);
        let hundred_and_one = "é".repeat(101);
        assert_eq!(
            ProjectName::new(&hundred_and_one),
            Err(ProjectNameError::TooLong { len: 101 })
        );
    }

    #[test]
    fn path_syntax_and_control_characters_are_rejected() {
        for (name, bad) in [
            ("a/b", '/'),
            ("a\\b", '\\'),
            ("a.b", '.'),
            ("..", '.'),
            ("a\nb", '\n'),
            ("a:b", ':'),
            ("a\0b", '\0'),
        ] {
            assert_eq!(
                ProjectName::new(name),
                Err(ProjectNameError::InvalidChar(bad))
            );
        }
    }

    #[test]
    fn leading_and_trailing_spaces_are_rejected() {
        assert_eq!(ProjectName::new(" a"), Err(ProjectNameError::EdgeSpace));
        assert_eq!(ProjectName::new("a "), Err(ProjectNameError::EdgeSpace));
        assert_eq!(ProjectName::new("   "), Err(ProjectNameError::EdgeSpace));
    }

    #[test]
    fn untitled_is_a_valid_name() {
        assert_eq!(ProjectName::untitled().as_str(), "Untitled");
        assert!(ProjectName::new(ProjectName::untitled().as_str()).is_ok());
    }
}
```

- [ ] **Step 2: Run to verify it fails**

Run: `cargo test -p infamous-domain project_name`
Expected: FAIL to compile (`cannot find type ProjectName`).

- [ ] **Step 3: Implement**

Add above the test module:

```rust
//! The name of a project: also its folder name, so it is validated once, here.

/// A valid project name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProjectName(String);

/// Why a name was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ProjectNameError {
    /// The name has no characters.
    #[error("a project name must not be empty")]
    Empty,
    /// The name is longer than [`ProjectName::MAX_LEN`] characters.
    #[error("a project name has at most 100 characters (this one has {len})")]
    TooLong {
        /// Characters in the rejected name.
        len: usize,
    },
    /// The name contains a character that is not allowed.
    #[error("{0:?} is not allowed in a project name")]
    InvalidChar(char),
    /// The name starts or ends with a space.
    #[error("a project name must not start or end with a space")]
    EdgeSpace,
}

impl ProjectName {
    /// Most characters a name may have.
    pub const MAX_LEN: usize = 100;

    /// Validates `text`.
    pub fn new(text: &str) -> Result<Self, ProjectNameError> {
        let len = text.chars().count();
        if len == 0 {
            return Err(ProjectNameError::Empty);
        }
        if len > Self::MAX_LEN {
            return Err(ProjectNameError::TooLong { len });
        }
        if let Some(bad) = text
            .chars()
            .find(|c| !(c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '(' | ')')))
        {
            return Err(ProjectNameError::InvalidChar(bad));
        }
        if text.starts_with(' ') || text.ends_with(' ') {
            return Err(ProjectNameError::EdgeSpace);
        }
        Ok(Self(text.to_owned()))
    }

    /// The name of a project that has not been named yet.
    pub fn untitled() -> Self {
        Self("Untitled".to_owned())
    }

    /// The name as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The project folder's name.
    pub fn folder_name(&self) -> String {
        format!("{}.infamous", self.0)
    }
}
```

- [ ] **Step 4: Run to verify it passes**

Run: `cargo test -p infamous-domain project_name`
Expected: 7 passed.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/domain
git commit -m "feat(domain): add the validated ProjectName"
```
