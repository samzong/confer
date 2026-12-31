# Lody session creation and relationship guard

A Lody `@role` mention is rewritten to "create a session with Lody MCP as that role". That rewrite is hard-coded in the app. `lody_session_create` records the current session as the opener. A top-level session with no opener, started from inside Lody or from Antigravity, Codex, Claude Code, or a terminal, uses `scripts/lody-shim create`.

The Duo skill directory contains `scripts/lody-shim`. In the commands below, `<skill-dir>` is that directory.

## How `lody-shim create` resolves the call

`<skill-dir>/scripts/lody-shim create` strips every `LODY_*SESSION_ID` variable and `LODY_AGENT_ROLE_ID`, then calls the Lody CLI. When `LODY_AUTH_URL` is missing, the shim reads the public cloud endpoint from the main-process bundle in the installed `Lody*.app/Contents/Resources/app.asar`. It prefers the Helper binary so the Dock icon does not bounce.

The script does not store role UUIDs. Each call resolves the role through `agent-role list` by id, exact name, or case-insensitive name, and rejects a role that is not available. One CLI call sets `attachCloudEphemeralSinks: false`, so it does not attach the cloud presence stream. When the result is `unknown (presence_unavailable)` for a role that is not bound to a remote machine, the shim reads `~/.lody/run/daemon.json` and probes the socket with `GET /state`. The role passes only when the local runtime is online and connected to the target workspace. Any other failure is a rejection. Pass `--role <name or id>`, or pass `--no-role` with `--agent <configuration>`. Inside Lody the default role is Head. Outside Lody you must pass the role, or the shim lists the online roles.

A single workspace is selected automatically. More than one workspace requires `--workspace`.

`--machine <id or name>` ignores case. When you omit it, a single-machine role uses the machine on the role. Otherwise the shim uses the current session or the local `machine-id`.

Inside Lody, an omitted `--project` keeps the local project id of the current session. A non-local project is an error. The shim does not fall back to chat. Outside Lody, when both `--project` and `--repo` are omitted, the shim matches the caller `cwd` to a project already registered on this machine. It tries the current directory, `git --show-toplevel`, and `git --git-common-dir`. It accepts `git --git-common-dir` only after a two-way comparison that shows the worktree `gitdir` points back at a valid repository. That covers a subdirectory and a real `gmc` worktree, and it rejects a fake `.git` pointer file. If the directory is still unknown to Lody but it is the root of a verified local Git repository, the shim runs `lody project add`. A directory that is not Git and not registered stays rejected.

## Relationship guard for `lody-shim hook`

Claude, Codex, rx, and Antigravity run `"<helper>" hook` on `PreToolUse`. The table below is the only document source for the relationship rules.

The hook reads `LODY_AGENT_ROLE_ID` from the caller process and the target `agentRoleId`. It maps the id to a case-insensitive role name through `${XDG_STATE_HOME:-~/.local/state}/lody-shim/roles.json`. The cache is bucketed by `workspaceId` and expires after one hour. An unknown or expired id refreshes the whole list with `agent-role list --all-pages`, unless `LODY_SHIM_OFFLINE=1` is set. The refresh drops roles that were deleted or renamed.

The Lody MCP server does not enforce the Head ban or the Reviewer and Fast dispatch limits. When neither the cache nor the live catalog can prove a role id, the hook denies the call.

Head, Fast, and Reviewer each have their own rule. Every other proved custom role, including Builder and a new custom role, is a standard role.

When `LODY_SESSION_ID` is set and `LODY_WORKSPACE_SESSION_ID` is empty, the hook cannot tell the relationship of an old process. It denies the create and tells you to restart. A non-empty `LODY_PARENT_SESSION_ID`, or a non-empty `LODY_WORKSPACE_SESSION_ID` that differs from `LODY_SESSION_ID`, means the caller is a tab. `openedBySessionId` alone does not mean a tab.

A process whose relationship is known, but whose role variable is missing, is handled as follows. If it has an opener, the hook denies the create and returns the request to the host. If it has no opener, it is a user top-level session with no role. A denied tab tells you to restart the session so the role variables load. A process that started before the upgrade must be restarted before it receives the new variables.

| Caller | Target role | Required relationship and parameters |
|---|---|---|
| Any session | Head | Top-level, and only `scripts/lody-shim create --role Head`. MCP create is denied. |
| The caller is a tab | Any other role | Deny. Return the request to an independent sender. An independent `workContext` does not bypass this row. |
| Head or a standard role, including Builder and a custom role | Standard role or Reviewer | Independent. Pass a `workContext` that you read from the catalog. Do not pass `useCurrentSessionAsParent:true`. |
| Head or a standard role, including Builder and a custom role | Fast | An independent session passes `workContext`. Two writers need a `gmc` worktree first. A same-directory read-only tab passes `useCurrentSessionAsParent:true` and does not pass `workContext`. |
| No native role id, and `LODY_OPENED_BY_SESSION_ID` is set | Any other role | Deny. Return the delegation to the sender. |
| A user top-level session with no role, and the caller is not a tab | Any role except Head | Independent session only. Pass `workContext`. |
| Any other caller, including Reviewer and Fast, or a pair that is not in this table | Any other role | Deny. Return the request to Head or Builder. A different relationship parameter does not grant permission. |

An independent session does not guarantee file isolation. A `local` `workContext` can still use the original project directory. The hook forces the relationship parameters above. It does not prove `gmc` worktree ownership, a read-only boundary, or the real directory. The sender still has to make sure of those facts. A tab shares the caller directory. Only an independent session can create its own tab.

`create_many` shallow-merges `defaults` over `item`, then applies the role and relationship rules to each item. A nested object is replaced as a whole. A per-item denial is prefixed with `items[i]:`.

| Condition | Result |
|---|---|
| `agentRoleId`, `defaults.agentRoleId`, or any `items[].agentRoleId` resolves to Head | Deny, and return the `lody-shim create` command. The denial stands even when the item overrides the field. |
| `create` is only `{operationId, resume:true}` and `operationId` is non-empty | Allow the resume. Skip the create rules. A tab can resume. A resume that includes any other field is denied. |
| `create`, or the merged `item`, has no non-empty string `agentRoleId` | Deny. Do not create a session that lacks `agentRoleId` and still claims a role. |
| A non-empty `LODY_AGENT_ROLE_ID`, or any `agentRoleId` under test, cannot be proved from a fresh cache or from `agent-role list --all-pages` | Deny. An offline or partial page must not let Head, Reviewer, or Fast cross their limits. |
| The pair is not in the relationship table, or a tab request also passes `workContext`, including `null` | Deny. Name the correct parameters or the sender who has permission. |
| An independent session has no valid `workContext` | Deny. Require a `local` `projectId` or a `github` `repo` that you read from the catalog. |
| The call passes `workContext:{kind:"chat"}` and the caller `cwd` is inside a Git worktree | Deny, and require a project binding. A `cwd` with no project can use `chat`. Also deny when `cwd` is missing, relative, or not present, when the Git probe exceeds 3 seconds, or when Git is not found. |
| The input cannot be parsed | Deny. |

## Host matchers, moves, and trust

- Claude Code uses the matcher `mcp__lody__lody_session_create|mcp__lody__lody_session_create_many` with `onFailure: "block"`.
- rx loads the same hook from `PreToolUse` in `~/.rx/hooks.json`. The matcher string matches Claude. rx matches it as an unanchored regular expression. A hook exit of 0 that prints JSON with `permissionDecision:"deny"` is a denial through `hookSpecificOutput.permissionDecision`. A non-zero hook exit is also a denial.
- Codex uses the regular expression `^mcp__lody__lody_session_create(_many)?$`. Codex runs only a hook you have trusted. After you add or change the command, trust that entry in the Codex TUI `/hooks` screen. The entry is active when `[hooks.state]` in `~/.codex/config.toml` contains the matching `trusted_hash`. Because `scripts/lody-shim` resolves the role catalog at runtime and does not store role UUIDs, a rebuilt or new role in Lody does not require a script edit or a new `/hooks` trust.
- Antigravity loads the named hook `lody-shim` from `~/.gemini/config/hooks.json`. The matcher is `^(mcp_lody_lody_session_create(_many)?|call_mcp_tool)$`. It covers the direct MCP tool name and the lazy entry `call_mcp_tool`. The hook applies to session-create calls only when `ServerName == "lody"`.

When you update the Duo skill, point each host hook at `<skill-dir>/scripts/lody-shim hook`. Remove a Lody matcher whose command is exactly `<skill-dir>/scripts/lody-shim hook`, whose file is deleted, and whose path is not a symlink. Keep an existing file, a symlink, any other matcher, and a command that has extra arguments. A matcher and a trust record prove only that the configuration exists. The hook is active only after you exercise it from that host.
