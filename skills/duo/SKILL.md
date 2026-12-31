---
name: duo
description: Run one task in the current session, or split independent work across Builder, Reviewer, Fast, and Head. Use inside Lody through Agent Roles, and from another host through the lody-shim in this skill. Trigger when the user asks for duo, parallel work, a model comparison, or a review that has not seen the writing session.
---

# Duo

Duo is the collaboration contract for Lody and for other coding-agent hosts. The host configuration selects the model. This skill does not name a model or a model version.

This directory is the Duo skill. It contains `SKILL.md`, `scripts/`, `references/`, and `assets/`. In the commands below, `<skill-dir>` is this directory. The session shim is `scripts/lody-shim`. Copy or link this whole directory. A partial copy does not run the shim or the board. Install steps for a person are in [README.md](README.md).

Install this directory next to the Confer skill. The link to Confer must resolve as `../confer/SKILL.md`.

Duo plus Lody requires two programs that this repository does not include. Install both before you use this skill. Copy the two English sentences from [README.md](README.md) into the global `AGENTS.md`. A repository `AGENTS.md` does not replace that file.

- `gmc`, for Git worktrees
- `land`, for observation, readiness, and merge

These programs are optional. Run a step that names one only when it is installed:

- `recall`, for search across saved coding sessions
- `pre-ship`, for the commit gate
- `liability-review`, for the independent review packet

Do not install `ship`, `systematic-debugging`, or `merge-gate` as part of Duo plus Lody. In the sections below, run `pre-ship`, `ship`, or `liability-review` only when that program is installed.

## Work in the current session

Do the work in the current session when the task is one change, one page, or one document. Do not add a coordinator that writes no code.

The required path is `gmc wt`, implementation, a test at the real entry point, then `land`. Run `pre-ship` only when it is installed. Open the draft with `ship` only when `ship` is installed. Start a cold Reviewer only when `liability-review` is installed.

## Use more than one agent

Use more than one agent in these cases:

- You have two or more independent goals, or one goal that splits on directories that do not overlap.
- The user asks two or more models to try the same task.
- The result needs a review from a session that did not write the change, or a high-consequence design needs a counterexample from another vendor.

When you move from a plan to execution, or you assign a new role across an independent wave, start a new session. Use `lody-shim create`, or a subagent that does not inherit this conversation (`fork_turns: "none"` where the host supports it). Carry the original user request, the hard specification, and the facts you already proved. Start from an empty context. The user does not fill a handoff card.

One exception exists. A wave milestone review can return to the original owner for another review or a repair.

After a slice enters development and `ship` then `land`, keep the same `Builder` session and the same `executor`. This includes repairs and the merge after review. Change the session only for the vendor-block handover below.

## Roles

1. Builder owns the change. Builder reads the code, the callers, the running state, and the existing edits. Builder compares the current path with the strongest simpler path. Builder decides ordinary technical choices. Builder writes in one directory, or in one separate `gmc` worktree. Builder can ask Fast for a lookup or a small mechanical edit. When delivery is authorized, Builder runs the repository gates and then runs `land` in the original session. Builder runs `pre-ship` only when it is installed. Builder opens a draft with `ship` only when `ship` is installed. Builder starts a new private Reviewer in parallel with remote CI only when `liability-review` is installed.
2. Reviewer is a new private session. Reviewer has not seen the writing session and did not draft the design. When `liability-review` is installed, Reviewer follows `references/independent-review.md` in that skill. The packet name is `final-target independent review packet`. Depth follows the consequence tier, `T1` or `T2`. Reviewer is read-only on source, configuration, Git, and external state. A behavior probe lives in a temporary directory outside the repository, and Reviewer deletes it before return. The caller compares the target fingerprint and the workspace before and after the review. A write by Reviewer voids the review.
3. Fast does two jobs only. Fast looks up facts and cites `file:line` or the command output. Fast also makes a local edit when the goal, the files, the method, and the acceptance test are already fixed. Fast keeps one writer per worktree. Fast does not push and does not open a pull request, unless the sender assigned that edit and Fast owns a separate worktree. Then Fast can make a local signed commit. If the cause is unknown, the design is open, the change crosses modules, or the consequence is high, Fast stops and returns the facts and the gap. The sender repeats any command that changes the conclusion.
4. Head runs only for many independent goals, a split that needs an audit, or a comparison of models. Head does not edit product code. Head does not relay a single ordinary task.

BuildX uses the Builder text with a model from another vendor. ReviewX does the same for Reviewer. Use them only in the vendor-block handover below.

## Wave DAG

Head first narrows the cause and the shared hot spots.

If the conflict-free slices are two or fewer, send one or two Builder sessions. Do not start a multi-wave Head for that case. If two slices must run in order, one Builder can finish them in order, or use a stack of branches.

Create a wave ledger only when the work really needs more than one wave. The only mutable ledger is `$XDG_STATE_HOME/duo/<slug>/wave-dag.json` (default `~/.local/state/duo/<slug>/wave-dag.json`). Do not create a second `state.json`. Do not hand-edit the large JSON. Do not force-migrate an in-flight task that has no `schema_version`.

Create it with this command. Pass the JSON on stdin. The first revision is 0.

```bash
python3 <skill-dir>/scripts/duo-dag.py apply <slug> --expect-revision 0
```

The JSON has top-level `repo`, `baseline_branch`, `head_session_id`, `workspace_id`, and `nodes`. Each node has `id`, `wave_hint`, `is_fix`, `depends_on`, `status`, `owned_paths`, a non-empty `required_gates` array, and `review_tier` (`T0`, `T1`, or `T2`). Optional fields are `slot_hint`, `high_risk_surfaces`, `pr_number`, `pr_url`, `session_id`, `reviewer_session_ids`, `assigned_slot`, `head_sha`, and `merge_sha`.

Later node moves, milestone records, and new edges use `duo-dag.py check <slug>` and `duo-dag.py apply <slug> --expect-revision <N>`. `duo-dag.py` does not read or write `land/queue.sqlite3`.

Nodes that share a database migration sequence, an OpenAPI artifact, or the same core contract file must have a directed dependency edge.

After the ledger exists, start the local read-only board once:

```bash
<skill-dir>/scripts/board.sh <slug>
```

You can also run `duo board <slug> --url` when that command is on `PATH`. The board listens on `127.0.0.1:47321`. It mounts `assets/index.html` and `$XDG_STATE_HOME/duo` without copying them. Return the board URL to the user. Do not generate or copy HTML for each task.

On macOS, `<skill-dir>/scripts/install-app.sh` builds `Duo.app` and records the board script path from this skill directory.

### Unlock the next node from its direct edges

Read `dag_ready_candidates` and the active slots from `duo-dag.py check <slug>`. Before you dispatch a node, make sure that every direct upstream pull request is `MERGED` on GitHub. For each of those pull requests, `git merge-base --is-ancestor <merge_sha> origin/<baseline_branch>` must succeed.

When a concurrency slot is free, sync `origin/<baseline_branch>`, run `gmc wt add`, and dispatch Builder. Do not wait for a slow pull request that is not an upstream of this node. Do not create the downstream worktree early.

A slot counts a Reviewer that runs a heavy integration test or Docker Testcontainers.

### Wave milestone seam review

This review adds to the gates of each pull request. It does not replace them.

Run it when two or more parallel Builder pull requests have merged and the wave reaches a seam. A seam is the point before a heavy integration downstream, or the final review of the whole graph. A single chain, or two or fewer small edits that do not overlap, does not trigger it.

Head starts a read-only Reviewer on the joined range `<wave_base_sha>..origin/<baseline_branch>`. Reviewer looks for cross-pull-request drift that one pull request cannot see: a repeated implementation, two state machines, a split contract, a port or route that one side adds and the other removes, or a drift from the accepted specification. Reviewer does not repeat the local findings of one pull request.

A finding needs `file:line` and the path that fails. Head routes it to the open Builder or BuildX session that owns that node in `wave-dag.json`. If the seam crosses two modules, Head names one owner session and one write range. Start a new Builder only when the host cannot continue the original session. The new session receives the original pull request diff and the evidence.

The original session first tries to refute the finding with `E0` or `E1` evidence. If Head accepts that refutation, close the finding. If the drift is real, Head runs `gmc wt add fix/<slug> -b origin/<baseline_branch>` from the latest `origin/<baseline_branch>` and gives that worktree to the same session.

Register the repair with `duo-dag.py apply` and `add_seam_fix`. The node has `is_fix: true`, `required_gates`, and `review_tier`. Add `depends_on` only on affected `pending` downstream nodes. Do not add an edge after a downstream node has started and then treat that node as unsent. Other nodes with no dependency continue.

The repair follows the normal pull request gates and the task line budget. If the budget is exceeded, stop and ask for authorization. After the repair merges, review only the affected seam. Count the repair in the `h1` to `h3` repair budget.

### Before you bubble a routine block

When a Builder reports a document limit, a single-file size gate, or a missed Ready step, Head sends that Builder back to fix the structure. An example is a module split or an update of the real owner document. Head does not ask the user for a mechanical `豁免`, and Head does not grant one.

### Organization repositories

The original Builder, in the original session, runs final integration, controlled merge, Ready handoff, and the receipt read-back through the `land` skill. Head does not run `gh pr merge`.

When the user explicitly authorizes reviewers and a post-review merge for one organization batch, Head writes `authority_evidence` that covers that set of pull requests. Builder then runs `explicit-merge`. After Head reads `MERGED`, Head cleans the worktrees it created, under the `gmc` skill, and unlocks the next nodes from their direct edges.

Head then reads the final state and writes one harvest packet.

## Host channel

Before you create a Lody session, continue one, or register `lody_automation`, read [references/lody.md](references/lody.md). Role text for Lody Settings is in [references/agent-roles.md](references/agent-roles.md).

On Codex, Antigravity, GitHub Copilot, Claude, and similar hosts, pick the channel from the kind of brain you need:

- Same model, more concurrency, or a cold context. This covers parallel Builder work, parallel Fast lookups, and a normal `T1` Reviewer. Prefer a host subagent that does not inherit this conversation. If the host has no such subagent, use [Confer](../confer/SKILL.md).
- Another vendor. This covers a model comparison, a `T2` review from another vendor, or a second opinion on a hard design point. Use [Confer](../confer/SKILL.md). Pick an agent that is installed on this machine. Do not write a model version into this skill or into the prompt.

This session is not a Confer seat. A Confer room does not take a single task away from this session.

## Vendor safety block

Use this handover only when an authorized engineering task is blocked by a vendor safety classifier and the session cannot continue in place. Examples of the task are a sandbox, Wasm, FFI, seccomp, cryptography, authentication, or a security-fix audit. Examples of the block are `flagged for possible cybersecurity risk`, `apply for Daybreak access`, or the same refusal from another vendor.

Do not resend or rephrase the prompt in the blocked session.

If Builder is blocked, stop the old writer first. Cancel in-flight operations and automations. Make sure that the session is `idle` and the queue count is 0. Two writers must not touch the same `gmc` worktree.

If a pull request is open and registered in `land-queue.py`, run `show <delivery-id>` and clear the old `executor`. For `registered` or `queued`, run `withdraw`. For `held`, run `withdraw` with the current token and read back `state=withdrawn`. For `submitting` or `uncertain`, run `reconcile` first. If it did not merge, Head audits that the old executor has stopped and that no request is in flight, then runs `recover`.

Then start the replacement writer. Inside Lody the role is BuildX. On another host, use a role from another vendor, or [Confer](../confer/SKILL.md). The replacement takes the same `gmc` worktree. Read `git status` and `git diff` and keep the valid work. If a pull request exists, `register` again with the new `executor`. Keep the same pull request and the remaining `h1` to `h3` budget. A tool change does not reset the budget. Finish through `ship` and `land`.

After Lody and `land` have cleared the old seat, record the new `session_id` with `duo-dag.py apply` and `update_node`, including `failover_from_session_id`. Later seam reviews return to that session.

If Reviewer or Fast is blocked, stop that child session. Dispatch the same fingerprint through another vendor. Inside Lody, send Reviewer to ReviewX, or use Confer when ReviewX is missing. Fast goes to another session, or the main writing session repeats the lookup.

## Compare models

When the user asks for more than one version of the same task, the current session or Head sends the original request unchanged. Do not compress the specification, the taste constraints, or the exclusions.

1. For a document or a page, give each agent its own output directory, such as `.local/<slug>-<agentA>`. After they finish, open the previews and show the paths and the differences.
2. For code, run `gmc wt add` for separate worktrees, such as `<slug>-a` and `<slug>-b`. Each Builder implements, runs the gates, and makes a local signed commit. Do not push. Do not open a pull request. The main session then runs the gates in both worktrees and compares `git diff --numstat`, real behavior tests against fake mocks, and a clean worktree. Recommend one result. After the user picks a winner, keep the loser worktrees and local branches under the `gmc` retention rules. Remove a loser only after the user explicitly says to remove it. Then send the winner through `ship` and `land`.

## Boundaries

Each dispatch states the goal, the absolute path, the decisions already made, the authority, the single write range, and the acceptance test. Do not send credentials or unrelated private text.

A partner does not start another partner. The partner returns that request to the sender.

`merge-gate` creation and ledger writes are paused. Skip them, including on an owned repository. Do not create a `## Merge gate` contract, a label, or a `gate-miss` or `gate-false-block` issue, and do not propose one. Run the `merge-gate` skill only when the user asks for it in this turn.

A Confer seat appends `resume_command` for each finished seat at the end of its report.

A finished tool call is not acceptance. Read the result at the entry point the user will use.

After acceptance, leave the partner session open. Do not archive it unless the user asks.
