# Lody Agent Role templates

Paste these templates in Lody under Settings, then Agent Roles. The four standard roles are Builder, Reviewer, Fast, and Head. BuildX and ReviewX are the other-vendor fallbacks.

This repository does not lock a model name, a machine id, or an agent configuration id. Set the agent, the model, the reasoning depth, and the permission mode on the Lody screen. A model change does not require an edit in this repository.

| Role | Default entry | Responsibility | Template |
|---|---|---|---|
| Builder | Yes, daily default | Owns delivery for one task, and can run in parallel worktrees | [builder.md](agent-roles/builder.md) |
| BuildX | Other-vendor fallback | Takes a Builder worktree when a vendor safety filter blocks an allowed task. Bind a different vendor. Reuse the Builder template. The prefix is `[BuildX]`. | [builder.md](agent-roles/builder.md) |
| Reviewer | On demand | Read-only review in a new private context. Cover T1 and T2. Prefer a model from another vendor than Builder. | [reviewer.md](agent-roles/reviewer.md) |
| ReviewX | Optional fallback | Read-only review when Reviewer is blocked by a vendor safety filter. Bind another vendor. Reuse the Reviewer template. The prefix is `[ReviewX]`. | [reviewer.md](agent-roles/reviewer.md) |
| Fast | On demand | Parallel read-only lookup, and a mechanical edit whose rules are already fixed | [fast.md](agent-roles/fast.md) |
| Head | Explicit `@Head` only | Many goals, hot-spot conflicts, and a comparison of models on one task | [head.md](agent-roles/head.md) |

## Maintenance

You can edit, delete, or add a role in Lody at any time. `scripts/lody-shim` in this skill does not store role UUIDs. It reads the workspace role list at runtime and caches `{roleId: roleName}` in `${XDG_STATE_HOME:-~/.local/state}/lody-shim/roles.json`. The cache refreshes when it expires or when it sees an unknown `roleId`. A role change does not require an edit to `scripts/lody-shim` or a new Codex `/hooks` trust.

The relationship rules classify the role name without case sensitivity. Head, Fast, and Reviewer keep their own limits. Every other role, including Builder and a new custom role, uses the standard independent project session rules.

Reviewer runs only as an independent session with a project `workContext`. Reviewer does not run as a tab in a shared directory.
