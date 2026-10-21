# Task 10 — `domain`: the project holds its listening settings

> Task 10 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 9 · **Can run in parallel with:** 4, 5, 15 · **Shared files:** `crates/domain/src/project.rs`, `crates/adapters/storage/src/convert.rs` (one literal)

`Project.practice: PracticeSettings` (L2). Because the session compares the project with its saved
copy to decide "dirty", and listening settings must **not** make the project dirty, the comparison
must ignore them: `Project` gets `same_content(&self, other)` that compares everything **except**
`practice`, and the session (Task 13) uses it for the dirty flag.

**Files:**
- Modify: `crates/domain/src/project.rs`
- Modify: `crates/adapters/storage/src/convert.rs` (the `ProjectParts` literal: `practice: PracticeSettings::default()`; Task 11 reads it)

**Interfaces:**
- `ProjectParts { …, pub practice: PracticeSettings }`
- `Project::practice(&self) -> &PracticeSettings`, `Project::set_practice(&mut self, PracticeSettings)`
- `Project::same_content(&self, other: &Project) -> bool` — equality ignoring `practice`

- [ ] **Step 1: Write the failing tests** (in `project.rs`'s tests):

```rust
    use crate::{PracticeSettings, Speed};

    #[test]
    fn listening_settings_are_stored_but_not_content() {
        let a = project();
        let mut b = a.clone();
        b.set_practice(PracticeSettings { speed: Speed::new(0.8).unwrap(), ..PracticeSettings::default() });
        assert_ne!(a, b, "the settings are part of the project value");
        assert!(a.same_content(&b), "but not of its content");
        let mut c = a.clone();
        c.rename(crate::ProjectName::new("Other").unwrap());
        assert!(!a.same_content(&c));
    }

    #[test]
    fn listening_settings_survive_parts_and_restore() {
        let mut p = project();
        p.set_practice(PracticeSettings { speed: Speed::new(1.25).unwrap(), ..PracticeSettings::default() });
        assert_eq!(Project::restore(p.parts()).unwrap().practice(), p.practice());
    }
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-domain project::`; FAIL to compile.

- [ ] **Step 3: Implement** the field (`new`/`from_graph` default it, `parts`/`restore` carry it), the two accessors, and

```rust
    /// Equal in everything but the listening settings (those never make a project dirty).
    pub fn same_content(&self, other: &Project) -> bool {
        let mut other = other.clone();
        other.practice = self.practice.clone();
        *self == other
    }
```

(A clone per call: the session calls it once per command; projects are small.) Fix the storage
literal.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-domain && cargo test -p infamous-adapter-storage`; PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/domain crates/adapters/storage/src/convert.rs
git commit -m "feat(domain): the project holds its listening settings, which are not part of its content"
```
