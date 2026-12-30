---
name: confer
description: Coordinate Claude Code, Codex, Cursor Agent, Grok, Antigravity CLI (gemini), GitHub Copilot CLI, Kimi Code, Devin for Terminal, OpenCode, Rx, and Pi through private local MCP rooms. Trigger when the user asks to list models, explain or change model preferences, consult another agent, have multiple agents investigate independently, divide planning and implementation, compare answers, or request an independent review without copying between terminals.
---

# Confer

Create a room only when another coding agent can materially improve the task, not for a routine question the current agent can answer and verify directly.

The host acts as the management agent: choose seats, divide work, control relays, verify results, and synthesize the answer. The host is not an execution seat.

Confer MCP owns room metadata, native session routing, and message delivery. Use Confer for model discovery. Never run a command from catalog output. Never start a participant session outside Confer or create another room state file.

## Create the Room

Honor explicit choices for agent, model, reasoning effort, participant count, role, and independence. A model family name is an explicit model choice. Resolve it to `agent` and `model` before `create_room` or `add_seat`. Never put a model name in `agent`.

### Resolve model names

Use the three model tools without a room or workspace. Keep an existing seat on its original route. A preference change affects only new seats. If the user wants a different route for an existing conversation, explain that a new seat starts a separate session.

1. For an agent name alone, set `agent` and leave `model` unset. For a model name, call `resolve_model` before you create the seat. Treat an unfamiliar name as a possible model. A CLI or plugin with that name does not establish availability.
2. Pass the requested name, version and effort. For a one-time choice, also pass `agent` as an agent ID or an exact route ID. Do not save it. A bare name selects the latest version on the chosen route. Preserve a native ID and its variants.
3. Use `selected` as the seat configuration. Add the name and instructions. Report the actual agent and model. For a temporary choice, include the expiry time.
4. If `selected` is null, inspect `reason`, `alternatives` and `unavailable_catalogs`. Ask only for the unresolved model, route or effort. Never substitute a different family. A failed lookup does not prove absence. For a missing catalog, use an exact native ID and agent the user explicitly supplied.
5. If delivery fails, report the failure. Never retry on another subscription or change an existing seat. Inspect uncertain work before any new dispatch.

For discovery, call `list_models`. Group routes under each model. Show the effective preference and alternatives. For “why this route?”, call `resolve_model` and report the reason, matching preference and expiry. If `omitted` is positive, narrow the query or use `full_output: true`. If a host lacks the model tools, refresh its Confer MCP connection and schema.

### Personal preferences

Only an explicit user request can change preferences. Use `model_preferences` with `action: "list"` to inspect the current rules. For “prefer Pi for Gemini”, use `{"action":"set","model":"gemini","prefer":["pi"]}`. Use the model name for a narrower rule. For an ordered fallback, include only routes the user explicitly approved. If several subscriptions offer the same model, use the exact `route` from the catalog.

Quota checks are optional. For a quota question, a known shortage, or a request to switch until reset, pass `include_quota: true`. Treat unknown quota as unknown. Never assume that a small positive balance is zero. If the route is exhausted, offer a listed alternative before sending any message. Ask whether to switch once or until reset unless the user already specified the scope.

For a temporary rule, pass the verified `reset_at` of the exhausted route as `until`. Use a family only when the user authorizes the entire family. If no reset time is available, ask for an end time or use a one-time choice with permission. Never turn a temporary request into a permanent rule.

Use `action: "clear"` with the stored model key to remove its rules. Add `temporary_only: true` to retain the permanent preference. For all scopes, use `model: "*"` only on explicit instruction. Confirm the resulting choice with `resolve_model`.

### Role presets

Confer ships with no built-in roles. Call `roles` with `action: "list"` to read saved presets before you pass `role` on a seat. If a role is not saved, select a locally ready agent and pass `agent` and `instructions`. Do not pass an unsaved `role` name. Do not interrupt a task to request role setup.

Change roles only on explicit user instruction. Before you save a model role, call `resolve_model` to make sure that a local route exists. Save the role with `action: "set"`. Omit `agent` when the role must follow `model_preferences`, or set `agent` without `model` to track that agent CLI default. Leave both unset for an instruction-only role that can run on any locally ready agent.

If the user asks for starter roles, call `list_models` and propose presets for locally ready agents. Common starter presets are `reviewer` (read-only adversarial review), `architect` (read-only design refutation), and `fast` (narrow lookup with command citations). Pass task-specific boundaries in `seat.instructions`, which Confer appends after the role instructions. Use `action: "clear"` with a role name or `*` only on explicit request.

### Choose seats

When choices are open, select seats from the task:

- planning and architecture need a strong reasoning model and instructions that forbid edits;
- implementation needs the agent best suited to the codebase and explicit authority boundaries;
- review needs a private session that has not seen the authoring answer, and research comparisons need blind seats before any critique round.

Choose the number of execution seats from the task; there is no default count. Supply a positive `target_size`, explicit `seats`, or both. `target_size` excludes the host. Confer preserves explicit seats and automatically fills remaining positions, preferring agent types other than the host. The same agent, model, and reasoning effort may be used by multiple independent seats. Give seats short unique names and private instructions. Treat one room as one coordination context: add a new seat when a later phase needs another role, and retire a seat only after its delivery finishes and its role is complete.

Pass `"host_agent": "rx"` for an Rx host, `"host_agent": "kimi"` for Kimi Code, or `"host_agent": "devin"` for Devin for Terminal on create_room: confer's automatic host detection recognizes Claude, Codex, Cursor, Grok, Copilot, OpenCode, and Pi markers, while Kimi Code, Antigravity, Devin, and Rx expose no equivalent marker, so auto-detection would mislabel those hosts. Pass it explicitly whenever auto-detection may not identify the host.

Pi and Rx seats map `reasoning_effort` to the native `thinking` option (`off` / `minimal` / `low` / `medium` / `high` / `xhigh` / `max`). The selected model must support that value. Leave model and effort unset to use the agent defaults. Kimi Code seats' `reasoning_effort` is thinking (`on` / `low` / `high` / `max`). Devin seats do not accept `reasoning_effort`. OpenCode seats pass `reasoning_effort` through as the model's variant, such as `low` / `high` / `max` / `default`; the selected model must offer the value. Model IDs use the native provider/model format, such as `opencode/big-pickle`.

## Keep Seats Private

For independent work, send the same prompt separately or by multicast and wait for every required answer before sharing any of them.

Do not include another seat's answer in a follow-up unless the user asked for critique, debate, handoff, or collaboration. When forwarding, say whose result is being forwarded and what the recipient should do with it.

The host owns every relay. Do not create an automatic discussion loop.

## Use the Tools

Before creating a room, check only the current host session context. Reuse a room when its ID is already present there and the user has not asked for a new room. Create a room when the current host session has no room ID or the user explicitly asks for a new room, even if the workspace already has other rooms. Never infer reuse from the workspace alone.

Supply `workspace` from the current host task's actual absolute directory, not the MCP server's launch directory. Creation and current-scope discovery normalize it to its Git root, or keep the canonical supplied directory outside Git. Verify the returned root belongs to this task before using it on later calls. Never copy a different room's workspace to bypass a mismatch.

Use this sequence for the selected room:

1. Call create_room with workspace and target_size, seat specifications, or both only when a new room is required.
2. Call send_message with the verified workspace root for the task. Use selected recipients for private work and * only for a deliberate broadcast.
3. Call wait_output with that root and the returned delivery IDs.
4. Send targeted follow-ups or relays only when needed. Follow-ups to a busy seat join that seat's queue.
5. Add or retire seats with that root as task roles change without creating a replacement room.
6. Synthesize one answer for the user.

Use list_rooms only when the user explicitly asks to recover or continue an earlier room. Use current scope with the host task's workspace; use all scope without a workspace only when cross-workspace discovery is necessary. A listed room needs no resume step, but existing-room calls still require a workspace root verified against the host task. Discovery is not authority to operate in a different project.

Messages may run concurrently across different seats. Each seat has one FIFO queue. Confer reports native failures without retry.

If create_room or add_seat rejects an unavailable agent, the operation leaves room state unchanged. The host may choose another agent according to the user's instructions or personal skill and submit a new request. Confer does not replace explicitly selected agents. A failed delivery may already have changed files; verify its effects before retrying or assigning the work elsewhere.

To stop work when new information changes the task, call `cancel_delivery` with the verified root, `room_id`, and nonempty `delivery_ids`. Requested queued deliveries never dispatch. A `cancelled` result confirms only that the process tree Confer tracks stopped. Inspect detached or reparented processes separately. Cancellation does not retire the seat or undo side effects. Treat `answer_incomplete: true` as partial evidence. If cleanup leaves uncertainty, queued deliveries fail before dispatch. Inspect native work before clearing uncertainty. Do not use `retire_seat` to interrupt work.

After an MCP restart, queued messages and unfinished outputs are lost. `list_rooms` and refused deliveries include `previous_delivery_uncertain`, `uncertain_delivery_id`, and `resume_command`. Confer blocks dispatch to an uncertain seat, including messages already queued. Inspect native work first. Then call `clear_uncertain_delivery` with the verified workspace, `room_id`, seat name or ID, and the observed `uncertain_delivery_id` as `delivery_id`. A busy seat or changed marker is rejected. Clearing sends no message. Send a new message only after inspection and clearing. A released lease does not prove that native work stopped.

If `wait_output` returns `awaiting_answer`, read `question` and obtain the answer from the host. This delivery is terminal: Confer stopped the native turn without answering the question. Send the answer to the same seat as a new turn. If question cleanup failed, inspect the error and any uncertain marker first. Questions are not saved across an MCP restart.

After upgrading Confer, refresh the MCP connection and tool schemas. target_size now counts execution seats only; update older calls that included the host. Creation requires a positive target_size or at least one seat, and create_room and add_seat no longer return replacements. Calls that omit the required workspace are rejected; do not infer a fallback from the server's working directory or silently relocate an older room.

### Tool Signatures and Lazy MCP Calls

When the host exposes Confer lazily, such as through `call_mcp_tool` with `ServerName` set to `"confer"`, use the inline signatures below. Do not read external schema files before your first tool call. If a call returns a parameter error, read the schema file for that tool.

```text
list_models({ query?: string, agent?: string, include_quota?: boolean, full_output?: boolean })
resolve_model({ model: string, agent?: string, reasoning_effort?: string, include_quota?: boolean, full_output?: boolean })
model_preferences({ action: "list" | "set" | "clear", model?: string, prefer?: string[], until?: string, temporary_only?: boolean, full_output?: boolean })
roles({ action: "list" | "set" | "clear", name?: string, agent?: string, model?: string, reasoning_effort?: string, instructions?: string, full_output?: boolean })

SeatSpec = { role?: string, agent?: string, model?: string, reasoning_effort?: string, name?: string, instructions?: string }

create_room({ workspace: string, name?: string, target_size?: integer >= 1, host_agent?: string, seats?: SeatSpec[] })
add_seat({ workspace: string, room_id: string, seat: SeatSpec })
retire_seat({ workspace: string, room_id: string, seat: string })
list_rooms({ workspace?: string, scope?: "current" | "all", full_output?: boolean })
send_message({ workspace: string, room_id: string, recipients: string[], message: string })
wait_output({ workspace: string, room_id: string, delivery_ids?: string[], timeout_ms?: 0..600000, full_output?: boolean })
cancel_delivery({ workspace: string, room_id: string, delivery_ids: string[] })
clear_uncertain_delivery({ workspace: string, room_id: string, seat: string, delivery_id: string })
```

`create_room` requires a positive `target_size`, at least one entry in `seats`, or both. `list_rooms` defaults `scope` to `"current"` and requires `workspace` when `scope` is `"current"`. `send_message` requires a nonempty `message` and nonempty `recipients`, or `["*"]` alone for broadcast. `wait_output` defaults `timeout_ms` to `120000`, accepts `0` for a snapshot, and caps at `600000`. `cancel_delivery` requires at least one delivery ID in `delivery_ids`.

Some untyped MCP callers corrupt nested arrays or objects such as `seats`, `seat`, `recipients`, or `delivery_ids` into booleans, `null`, or empty arrays. If a tool error reports corrupted nested parameters, do not retry the same payload unchanged. For `create_room`, pass `target_size` set to `1` or one seat, then add remaining seats one by one with `add_seat`. For `send_message`, `wait_output`, `cancel_delivery`, or `add_seat`, call one target at a time or pass the nested field as a JSON string. For `model_preferences`, `prefer` also accepts a JSON array string.

By default, Confer keeps inline JSON output within 8,800 UTF-8 bytes so hosts do not spill tool output to files. `wait_output` and `cancel_delivery` strip terminal escape sequences, fold long text from head and tail, and set `output_folded` to `true`. If your task needs the full text of a folded delivery, call `wait_output` with `delivery_ids`, `timeout_ms: 0`, and `full_output: true`. If `list_rooms` reports `omitted_rooms` or `omitted_seats` and you need every entry, call `list_rooms` with `full_output: true`.

## Report the Result

Return a single conclusion, not a transcript dump. Preserve important disagreements and identify which evidence resolves them.

Report unavailable or replaced participants, failed deliveries, and timeouts. Do not credit an incomplete delivery.

For every seat that did work in this reply, end with its `resume_command` from wait_output so the user can take over that session in its own CLI. When a seat has no command, say its session cannot be resumed from the CLI. Do not give a command for a seat that still has queued or running deliveries.

Confer returns final answers, questions, and delivery state. Verify code, tests, commands, and repository state directly before presenting an agent claim as fact.

## Preserve User Authority

Room creation does not expand permission to edit files, create worktrees, commit, push, release, or contact external systems. Give every seat instructions consistent with the user's current authorization.

Confer does not isolate filesystems. Blind seats can still inspect the same repository, so message independence does not prove independent code state.

If the Confer MCP tools are unavailable, say that the MCP registration is missing and offer confer mcp install. Do not substitute copied terminal commands as if a room existed.
