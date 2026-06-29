# Task: {Human Title}

**Crate root:** `{/app/xbook}` (run all `cargo` commands from here. Paths below are relative to `{/app/xbook}` unless otherwise noted.)

**Crate name:** `{xbook}` (see `Cargo.toml`).

**Prerequisite:** {Application configuration complete — see [`complete/config-TASK.md`](complete/config-TASK.md). … Other refs: [`Architecture.md`](../Architecture.md) §X.}

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full {module/feature} in one pass.

---

## 1. High-level requirements

### Goal

{One paragraph: outcome-focused vertical slice. Bullet list of concrete deliverables. Name what callers receive and what is explicitly headless/testable. Reference Architecture.md §N when applicable.}

### Phase decomposition (context)

{Optional — include when this task is one slice of a larger phase.}

| Slice | Architecture §9 item | Task doc |
|-------|------------------------|----------|
| **N.M (this doc)** | {item} | `{name}-TASK.md` |
| N.M+1 (next) | {item} | to be written |

### Global success criteria (definition of done)

- [ ] All phases complete (leaf checkboxes in §3).
- [ ] `cargo build`, `cargo test`, and `cargo clippy --all-targets` succeed from `{crate root}`.
- [ ] {File layout matches §1 target tree.}
- [ ] {Feature-specific acceptance bullets — observable behaviors.}
- [ ] {Constraint bullets — forbidden deps, no TUI, no async, etc.}

### Out of scope

- {Deferred module or phase.}
- {Forbidden dependencies or patterns.}
- {UX scenarios deferred to later tasks.}

### Target layout

```
{crate root}/
├── Cargo.toml                          # {dependency notes}
└── src/
    ├── lib.rs                          # {module wiring}
    └── {module}/
        └── …
```

---

## 2. Type specification (reference — do not implement in one step)

Read **only** the subsection for the subtask you are executing.

### 2.1 Dependencies

{`Cargo.toml` additions or "no new runtime dependencies". Version guidance. Forbidden crates.}

### 2.2 {Module / type surface}

{Signatures, structs, enums, constants — code blocks and tables.}

### 2.3 {Next subsection}

{Continue numbering for each logical spec unit leaves will reference.}

---

## 3. Hierarchical work breakdown

### Dependency overview

```mermaid
flowchart LR
  A[Phase A: Wiring] --> B[Phase B: …]
  B --> C[Phase C: …]
  C --> G[Phase G: Integration gate]
```

| Phase | ID prefix | Depends on | Parallel with |
|-------|-----------|------------|---------------|
| A — {name} | `A.*` | — | — |
| B — {name} | `B.*` | A | C (after A) |
| … | … | … | … |
| G — Final verification | `G.*` | F | — |

**Recommended serial path for weakest agents:** `A → B → C → … → G` (skip parallelism).

---

### Phase A — {Phase title}

**Phase goal:** {One sentence.}

| Done | ID | Subtask | Files | Prerequisite |
|------|-----|---------|-------|--------------|
| [ ] | A.1 | {short title} | `{path}` | — |
| [ ] | A.2 | {short title} | `{path}` | A.1 |

#### A.1 — {Leaf title}

- [ ] **Leaf done** — {expected outcome}; verify: `{commands}`.
- **Context:** §2.1 only.
- **Do:** {strict instructions.}
- **Do not:** {explicit exclusions.}
- **Verify:** `cd {crate root} && cargo build`
- **Acceptance:** {observable pass condition.}

#### A.2 — {Leaf title}

- [ ] **Leaf done** — …
- **Context:** §2.2 only.
- **Do:** …
- **Do not:** …
- **Verify:** …
- **Acceptance:** …

**Phase A gate:** `cargo build` ✓

---

### Phase B — {Phase title}

{Repeat phase structure: goal table, leaf subsections, phase gate.}

---

### Phase G — Final verification

**Phase goal:** Full toolchain passes; {smoke test or operator checklist if applicable.}

| Done | ID | Subtask | Prerequisite |
|------|-----|---------|--------------|
| [ ] | G.1 | `cargo fmt`, `build`, `test`, `clippy` | All prior phases |
| [ ] | G.2 | {Optional manual smoke checklist} | G.1 |

#### G.1 — Toolchain gate

- [ ] **Leaf done** — all commands exit 0.
- **Do:** Run full verification from §8.
- **Acceptance:** `cargo fmt && cargo build && cargo test && cargo clippy --all-targets` — all pass.

**Phase G gate:** all toolchain commands exit 0 ✓

---

## 4. Agent prompt template (per leaf subtask)

Copy into a new session. Replace `{ID}`, `{TITLE}`, and the scope lines.

```markdown
## Subtask {ID}: {TITLE}

**Crate root:** {crate root}
**Prerequisite:** {list completed IDs, e.g. "A.1–A.3, B.1–B.3"}

### Scope (strict)
- Modify ONLY: {file list}
- Read ONLY: {name}-TASK.md §2.{n} and §3.{phase} for {ID}
- Reference: {Architecture.md sections, if any}
- Do NOT: {explicit exclusions for this leaf}

### Instructions
1. Implement exactly what §3.{ID} describes.
2. Run: `cd {crate root} && cargo fmt && cargo build` (and `cargo test` if the leaf adds tests).
3. Stop. Report: files changed, command output, and any spec ambiguity.

### Acceptance
{paste acceptance from §3 leaf}
```

---

## 5. Session handoff

After each leaf, append to your external notes (or PR description):

```markdown
### Completed: {ID} — {TITLE}
- Files: ...
- Tests added: yes/no
- Verify: `cargo build` / `cargo test` — pass/fail
- Next: {next ID}
- Notes for next agent: ...
```

Start the next session with **only** the handoff block + the prompt template for the next ID. Do not re-paste the full {name}-TASK.md unless the subtask needs a new §2 subsection.

---

## 6. Doom-loop mitigations

| Symptom | Action |
|---------|--------|
| Repeated compile errors on unrelated code | Re-read **Scope (strict)**; revert changes outside the leaf's files. |
| Same test failing ≥3 times | Stop; report failing test name and last output; do not rewrite entire module. |
| {Task-specific symptom} | {Task-specific action.} |
| Context feels full | End session; hand off with §5 template; next agent takes one new leaf only. |
| Spec ambiguity | Document convention in handoff; do not block other leaves. |

---

## 7. Mapping to Architecture.md Phase {N}

| Architecture item | This task | Deferred |
|-------------------|-----------|----------|
| {item} | {full / partial / —} | {later phase or —} |

**Next task after this doc:** {Phase N+1 — brief description. Task doc: `{next}-TASK.md` (to be written).}

---

## 8. Quick reference — verification commands

```bash
cd {crate root}
cargo fmt
cargo build
cargo test
cargo clippy --all-targets
```

{Optional: task-specific smoke commands, env vars, or `cargo run -- …` examples.}