# Lody session rules

This file is the Lody entry for [Duo](../SKILL.md). Duo owns roles, when to run alone, Wave DAG, seam review, vendor-block handover, independent review, write isolation, and model comparison. This file owns session creation, relationship limits, and the async `operationId`.

The session stays open after acceptance. Live role bindings for machine, agent, and model come from Lody. This repository does not store a model name or a role UUID.

The Duo checkout is the directory that contains `bin/lody-shim`, `devenv/lody_shim_lib.py`, and `skills/duo/`.

## Who starts a session

From a host outside Lody, keep the user request and the hard specification unchanged. Add the goal, a lead issue when one exists, the forbidden boundaries, the hot spots, the acceptance commands, and the end state. The end state is a personal-repository merge, or `Ready` plus handoff for an organization repository, or an authorized merge after review. The text must stand alone. It must not contain a placeholder.

Call the shim through the shell:

```bash
<checkout>/bin/lody-shim create --role Head --title '<4-9 English words>'
```

Pass the specification on stdin. Use `--role Builder` when the task is one goal, or when two or fewer slices do not conflict after you narrow the shared hot spots. Two slices that must run in order can stay with one Builder, or use a stack of branches. The user does not fill a template.

The shim binds the current Git repository. It accepts a subdirectory, a `gmc` worktree that points back at the main repository, and a local Git repository that Lody does not know yet. When the caller is inside a worktree, put the absolute path and the branch on the first line of the request.

For a multi-wave `--role Head` task, also run `<checkout>/skills/duo/scripts/board.sh <slug>`. Return the board URL and the `lody://session/...` link, then end the turn. Do not attach `schedule`, cron, or a background poll on the outside host.

Inside Lody, the daily entry is Builder, or a session with no role. Before the call, read `lody_session_create_options` for the current `sessionId`, `workspaceId`, `machineId`, and execution context. Finish one task, one page, or one local edit in the current session. The current session starts Reviewer for an independent review, and Fast for a lookup or a mechanical edit. Do not route that work through Head. A native sub-agent does not own a separate Lody host session.

Use Head only for many goals at once, a multi-wave audit split, or a comparison of models on one task.

`lody_session_create` records the current session as the opener. A top-level Head with no opener, started from an existing Lody session or from an outside host, must use the shim:

```bash
<checkout>/bin/lody-shim create --role Head --title '<4-9 English words>'
```

The rules are in [lody-session-hook.md](../../../docs/lody-session-hook.md). Head then runs inside Lody, where `lody_automation` exists. An outside host that has no event wait must not replace Head with a six-minute model cron.

## Choose a role and create the session

Empty-context starts, the seam-review return to the original owner, and the rule that one slice keeps one Builder and one `executor` come from [Duo](../SKILL.md). The vendor-block handover is the exception to the same-session rule.

Before dispatch, read the live role `id` and availability with `lody_agent_role_list` and `lody_agent_role_get`. Templates are in [agent-roles.md](agent-roles.md). If the user named a role and it is unavailable, report the block. Do not silently pick another role.

If an authorized task hits a vendor safety refusal such as `cybersecurity risk` or `Daybreak`, follow the handover in [Duo](../SKILL.md). The default map is Builder to BuildX, and Reviewer to ReviewX. If that role is missing, use [Confer](../../confer/SKILL.md). Record the reason in the report and in the state file.

Session relationships follow [lody-session-hook.md](../../../docs/lody-session-hook.md) and `bin/lody-shim`:

- Head, Builder, any other custom standard role, and a top-level session with no role can create sessions. Reviewer, Fast, and any tab session must not create a session.
- An independent session for Builder, Reviewer, another standard role, or Fast in its own worktree uses `useCurrentSessionAsParent:false`. Pass a `workContext` that you read from the catalog of `{kind:"local",projectId:<id>}` or `{kind:"github",repo:<owner/repo>}`. Inside a Git worktree, do not pass `workContext:{kind:"chat"}`. An independent session does not isolate the directory by itself. Two writers need a `gmc` worktree first. Put the absolute path and `git -C` in the brief. Do not pass `worktree:true`.
- A same-directory tab is only for a read-only Fast lookup. Head, Builder, or another standard role sets `useCurrentSessionAsParent:true` and does not pass `workContext`.
- Name a new session `[Role] <4-9 English words>`. Omit status words such as WIP, Done, and Fixed. After create returns `sessionId`, call `lody_session_rename_many` twice for an independent session, once with `scope:"tab"` and once with `scope:"group"`. A tab sets only `scope:"tab"`. If the name fails, correct it once in place. Do not open a replacement session, and do not stop delivery. Continue the same child task with `lody_session_chat`, including a seam review that returns to the original Builder. A new review after the target fingerprint changes needs a new Reviewer.

## Async work and a lost response

Use a unique `operationId` for each dispatch or continuation, and submit it asynchronously. After Lody accepts it, continue work that does not depend on it. Wait for the Lody completion notice. Do not poll `operation_get`.

For a multi-step task, record `sessionId`, `operationId`, worktree ownership, and acceptance state under `$XDG_STATE_HOME/duo/<slug>` (default `~/.local/state/duo/<slug>`).

When the partner finishes, it sends a short evidence packet to the sender `LODY_SESSION_ID` with `lody_session_chat`. The packet has the conclusion, the key commands and exit codes, the target fingerprint, and the items that were not tested. If the sender waits on `session.group` below, the brief tells the partner to write the packet under the agreed `$XDG_STATE_HOME/<skill>/<slug>/` path and end the turn. The partner calls `lody_session_chat` only for a block that needs the sender now.

If the partner is waiting on an external condition and has no `lody_automation`, it reports progress with a line that starts with "in progress". The sender records that and ends the turn.

When `lody_automation` is available, Builder and Head set this configuration before a multi-step delivery, a batch, or a model comparison:

```text
lody_automation({ command: { type: "configure", settings: { recoverCapacity: true, archiveAfterMerge: false } } })
```

`recoverCapacity` resumes in place after quota or model overload. `archiveAfterMerge: false` stops automatic archive after merge. Leave `autoDeliver` off unless the user asks for it. An open `autoDeliver` skips the `pre-ship` and `land-queue` gates.

For a model comparison, or a final wait for every child, you can register one `lody_automation` condition that reads `const { value: group } = await ctx.read('session.group')` and returns `{ resumeText }` only when `group.value === 'yes'`.

Do not use one `session.group` wait to block an already-green pull request in a multi-wave pipeline. Do not make Builder wait on Head. That wait is a cycle.

Child observation and approval waits come from `land-queue.py observe-automation` and `approval-automation`. For a new multi-wave task, Head registers one watchdog:

```bash
python3 <checkout>/skills/duo/scripts/watchdog-automation.py register <slug>
```

Pass the result to `lody_automation`. Do not hand-write a `watchdog*.py` or a copied JavaScript condition for each task.

Head keeps one `lody_automation` registration for every in-flight pull request. It wakes Head when a pull request is late, or when a child is `idle` and the automation `continuation.state` is `failed` or `cancelled`. `cancelled` includes `user_cancelled` while the pull request is still `isDraft=true` or the delivery is still `state="held"`.

Head reads the end of the child output first. If the cause is a vendor safety block, do not resend. Follow the Builder to BuildX or Reviewer to ReviewX handover in [Duo](../SKILL.md). Otherwise resend the original `resumeText` with `lody_session_chat`.

A bounded wait sets a positive integer `expiresAt` in milliseconds. A review wait of two hours is a normal bound, and you can register it again. Record the id under `$XDG_STATE_HOME/duo/<slug>/`. The JavaScript condition wraps every read and command parse in `try/catch` and returns `false`. Five uncaught exceptions move the automation to `failed` permanently.

During a multi-wave run, do not merge a pull request that changes the installed `land` skill. A `SCRIPT_VERSION` change invalidates queued waits.

A timeout, `SYNC_UNAVAILABLE`, `TARGET_TIMEOUT`, or a lost response does not prove that the call did not run. Read `lody_operation_get` or `lody_operation_list`, and `lody_session_status_many`, for the original request, the queue, and workspace side effects. Resume an accepted create with the original `operationId` and `{operationId, resume:true}`. To cancel a running action, call `lody_operation_cancel` first. Send a replacement only after `executionState=idle`, `queuedTurnCount=0`, and the side effects are known.

If `lody_session_create_options` returns `Session tool requires an active Turn`, wait for the next real Lody turn. If another `INTERNAL_ERROR` continues, the Lody MCP host is blocked. Report that error unchanged and use [Confer](../../confer/SKILL.md) for the independent review or the other-vendor question.

## Acceptance

The original Builder runs `land` after the `ship` draft. Accept the result against the Ownership and final checks section of the `land` skill. A green result has `isDraft=false`. A personal repository also needs the squash merge, the trailer, and worktree cleanup. A successful tool call or `Operation succeeded` is not acceptance. Read the real entry point and the source.

After acceptance, keep the partner session. Do not call `archive` on `lody_session_manage`, and do not call `lody_session_archive`. Include the partner link `[@Title](lody://session/SESSION_ID?workspace=WORKSPACE_ID)` in the report.
