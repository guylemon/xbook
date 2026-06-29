---
name: create-task
description: >
  Create a new agent-executable task document following the optimal structure
  used in docs/tasks/complete/*. Use when the user asks to create a task,
  write a TASK.md, scaffold a task doc, plan work for weak agents, or runs
  /create-task. Produces docs/tasks/{name}-TASK.md with the 8-section layout,
  hierarchical leaf breakdown, and per-session agent prompts. Do not implement
  the feature unless the user also asks for implementation.
metadata:
  short-description: "Create optimal agent task documents"
---

# Create Task Document

Create a new **agent-executable task document** that matches the structure
proven across all completed tasks in `docs/tasks/complete/`. The deliverable is
the markdown file — **not** the implementation — unless the user explicitly
asks to implement.

**Gold standard:** Read 1–2 completed tasks in the same domain (e.g. TUI tasks
reference `tui-skeleton-TASK.md`; API tasks reference `api-TASK.md`) before
writing. Every completed task uses the same 8-section skeleton.

---

## When to use

- User wants a new feature/task planned for incremental agent execution.
- User provides a brief, architecture section, or feature description and needs
  a full `*-TASK.md`.
- User says "create a task", "write the task doc", or `/create-task`.

**Do not use** for trivial one-file edits (skip full decomposition; implement
directly). **Use `task-breakdown`** instead when restructuring an *existing*
monolithic task doc — this skill creates from scratch.

---

## Workflow

### Step 1 — Gather requirements

If the user has not provided enough detail, ask **one question at a time**:

1. **Task name** — becomes filename `{kebab-name}-TASK.md` (e.g. `tui-search`).
2. **Goal** — one paragraph: what vertical slice ships when done?
3. **Prerequisites** — which completed tasks must be done first? (link
   `docs/tasks/complete/*.md` and relevant `docs/*.md` references.)
4. **Architecture mapping** — which `Architecture.md` §9 phase / slice? (read
   `docs/Architecture.md` if unsure.)
5. **Out of scope** — explicit negatives to prevent scope creep.
6. **Output path** — default `docs/tasks/{name}-TASK.md` (active tasks live
   outside `complete/` until finished).

### Step 2 — Read the repo (mandatory)

Before writing leaves, confirm facts — do not assume paths from prose:

| Source | What to extract |
|--------|-----------------|
| `Cargo.toml` | crate name, existing deps, dev-deps |
| `docs/Architecture.md` | phase, module layout, constraints |
| `docs/tasks/complete/*.md` | prerequisite links, naming, phase patterns |
| `docs/Error-Enum-Plan.md` | error variant expansions (if touching errors) |
| Relevant source dirs | files that already exist vs. need creation |

Record the **authoritative crate root** (typically `/app/xbook`; older docs
may say `/app` — match the actual `Cargo.toml` location).

### Step 3 — Plan the hierarchical breakdown

Decompose into **phases A–G** (adjust count to fit; always end with an
integration gate):

| Phase pattern | Typical content |
|---------------|-----------------|
| A — Wiring | `lib.rs`, empty module files, compile gate |
| B–D — Domain pieces | Independent units (parallel after A where safe) |
| E — Composition | Wire pieces together, `From` conversions, routing |
| F — Cross-cutting | Helpers, CLI hooks, behavioral tests |
| G — Integration gate | `cargo fmt`, `build`, `test`, `clippy` |

**Leaf rules** (from completed tasks):

- One leaf = one verifiable unit per agent session.
- Every leaf has: **ID**, **Context** (§2 subsection), **Do**, **Do not**,
  **Verify**, **Acceptance**.
- Every phase ends with a **Phase X gate** (runnable command).
- Include a mermaid dependency diagram + phase table (Depends on / Parallel with).
- Add **Recommended serial path** for weakest agents.

**Trait/type pattern** (repeat per type when applicable):

1. Variants + `Debug`
2. `Display`
3. `std::error::Error` (+ `source` if needed)
4. Focused unit test

### Step 4 — Write the document

Write to `docs/tasks/{name}-TASK.md` using the skeleton in
`references/TASK-SKELETON.md`. Fill every section; do not leave placeholders
like `{TODO}` in the final deliverable.

**Header block** (required, before §1):

```markdown
# Task: {Human Title}

**Crate root:** `{absolute path}` (run all `cargo` commands from here. Paths below are relative unless noted.)

**Crate name:** `{name}` (see `Cargo.toml`).

**Prerequisite:** {linked completed tasks + architecture/docs refs}

**How to use this document:** Execute **one leaf subtask per agent session**. After each leaf, run its verification commands, commit if using VCS, then start a **new session** with only the handoff summary (see [Session handoff](#session-handoff)) plus the next subtask prompt. Do not implement the full {module} in one pass.
```

**Section 1 extras** (when applicable):

- **Phase decomposition table** — if this task is one slice of a larger phase
  (see `tui-skeleton-TASK.md`, `hardening-TASK.md`).
- **Global success criteria** — checkbox list `- [ ]`; mirror Architecture
  acceptance items.
- **Target layout** — ASCII tree of files touched.

**Section 2** — Detailed spec only; instruct agents to read **only** the
subsection for their leaf. Use numbered subsections (`### 2.1`, `### 2.2`, …).

**Section 3** — For each leaf, include the checkbox line:

```markdown
#### {ID} — {title}

- [ ] **Leaf done** — {one-line summary of expected outcome}; verify: `{commands}`.
- **Context:** §2.{n} only.
- **Do:** ...
- **Do not:** ...
- **Verify:** `cargo build` (and `cargo test` when tests are added)
- **Acceptance:** ...
```

**Section 6** — Task-specific doom-loop rows (not only generic ones). Include
symptoms likely for *this* task (e.g. "Agent calls HTTP in draw loop").

**Section 7** — Map Architecture.md items → this task → deferred items.
End with **Next task after this doc** when the roadmap continues.

**Section 8** — Real project commands from the authoritative crate root.

### Step 5 — Calibrate granularity

| Signal | Action |
|--------|--------|
| Leaf touches >2 unrelated concerns | Split into two leaves |
| Leaf has no runnable verification | Add `cargo test` or observable command |
| Entire feature in one leaf | Decompose using wiring → domain → composition |
| >12 leaves in one phase | Group into sub-phases |
| Task is a small fix/review pass | Fewer phases (see `auth-review-fixes-TASK.md`) |

### Step 6 — Verify and deliver

1. Confirm every §1 success criterion maps to a leaf or the final gate.
2. Confirm prerequisite links point to `docs/tasks/complete/` paths.
3. Confirm §2 subsections are referenced by §3 leaf **Context** lines.
4. Tell the user:
   - File path written
   - Phase count and leaf count
   - Recommended serial path (e.g. `A → B → C → … → G`)
   - Prerequisites they must complete first

---

## Execution rules

1. **Read before write** — Inspect repo and completed task docs; match their
   tone, table formats, and leaf ID conventions (`A.1`, `B.3`, …).
2. **Do not implement** the feature unless the user also asks for code changes.
3. **Preserve intent** — All user requirements appear in §1 or §2; every
   requirement maps to at least one leaf.
4. **Prefer distributed tests** — Attach tests to the leaf that introduces
   behavior; consolidate in Phase G.
5. **Link completed work** — Prerequisites use
   `` [`task-name-TASK.md`](complete/task-name-TASK.md) `` from active task
   docs, or relative paths within `complete/` when writing from inside that
   folder.

---

## Relationship to other skills

| Skill | Role |
|-------|------|
| **create-task** (this) | New task doc from requirements → `docs/tasks/*.md` |
| **task-breakdown** | Restructure/decompose an existing monolithic task doc |
| **execute-plan** | Implement a design doc PR plan (different input) |

---

## Checklist before finishing

- [ ] Header: crate root, crate name, prerequisites, how-to-use paragraph
- [ ] §1: goal, global success criteria, out of scope, target layout
- [ ] §2: reference spec separated from executable breakdown
- [ ] §3: mermaid diagram, phase table, phases with gates, every leaf scoped
- [ ] §4–§6: agent prompt template, session handoff, task-specific doom loops
- [ ] §7: Architecture mapping + deferred items + next task note
- [ ] §8: verification commands from authoritative crate root
- [ ] Authoritative paths match repo (not assumed from old docs)