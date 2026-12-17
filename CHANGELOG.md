# Changelog


## [0.4.0-rc.1](https://github.com/samzong/confer/compare/v0.3.0...v0.4.0-rc.1) (2026-12-17)


### Features

* Run Pi as a seat or install Confer in Pi as a host ([#57](https://github.com/samzong/confer/pull/57)).
* Find models across agents with `list_models` and select a route with `resolve_model`. Use `model_preferences` for shared defaults or temporary overrides. Quota checks are optional ([#58](https://github.com/samzong/confer/pull/58)).

### Fixes

* Keep the preferred route when catalogs use different names for reasoning levels, model versions or aliases.
* Choose the base model by default when the same route also offers reasoning variants. Honor an explicit reasoning level.
* Show preview, Fast and dated variants in catalog searches. Select these variants only on explicit request.
* Discover model families from native catalogs in the Confer Skill ([#56](https://github.com/samzong/confer/pull/56)).
* Update serde_json to 1.0.157 ([#53](https://github.com/samzong/confer/pull/53)).

### Upgrade

Refresh the Confer Skill and reconnect your MCP host to load the three new tools. Existing rooms and sessions keep their original routes. See the [bilingual overview](https://github.com/samzong/confer/tree/v0.4.0-rc.1/docs/confer-overview) for the updated architecture.


## [0.3.0](https://github.com/samzong/confer/compare/v0.2.4...v0.3.0) (2026-11-25)


### Features

* **install:** add paired MCP and Skill host support ([#33](https://github.com/samzong/confer/issues/33))
* **codex:** archive retired seat threads and unarchive on resume ([#40](https://github.com/samzong/confer/issues/40))
* **adapters:** add Rx ACP backend ([#44](https://github.com/samzong/confer/issues/44))
* **mcp:** bound inline JSON output and harden nested tool inputs ([#46](https://github.com/samzong/confer/issues/46))


### Fixes

* **deps:** resolve cargo audit advisories ([#38](https://github.com/samzong/confer/issues/38))
* **delivery:** preserve native sessions and delivery state ([#39](https://github.com/samzong/confer/issues/39))
* **deps:** update url to 2.5.9 ([#45](https://github.com/samzong/confer/issues/45))


### Documentation

* **duo:** add unattended progress, Build Standard ownership, and Fast evidence rules ([#30](https://github.com/samzong/confer/issues/30))
* **duo:** sync host coordination and cancellation rules ([#41](https://github.com/samzong/confer/issues/41))
* **duo:** state that uncancelled queued deliveries run next ([#42](https://github.com/samzong/confer/issues/42))
* **duo:** rename design adviser to architect ([#43](https://github.com/samzong/confer/issues/43))


## [0.2.4](https://github.com/samzong/confer/compare/v0.2.3...v0.2.4) (2026-10-19)


### Features

* **types:** accept gemini as an alias for the Antigravity seat ([#22](https://github.com/samzong/confer/issues/22))
* **adapters:** stop and report task premise conflicts ([#25](https://github.com/samzong/confer/issues/25))
* **mcp:** add cancel_delivery for live deliveries ([#27](https://github.com/samzong/confer/issues/27))


### Fixes

* **deps:** update rustls to 0.23.46 ([#24](https://github.com/samzong/confer/issues/24))


### Documentation

* **skills:** add optional duo skill for host-led collaboration ([#21](https://github.com/samzong/confer/issues/21))
* **agents:** add merge gate contract ([#23](https://github.com/samzong/confer/issues/23))


## [0.2.3](https://github.com/samzong/confer/compare/v0.2.2...v0.2.3) (2026-10-05)


### Features

* **mcp:** report seats whose last delivery ended without a result ([#18](https://github.com/samzong/confer/issues/18))
* **adapters:** add OpenCode via native ACP ([#20](https://github.com/samzong/confer/issues/20))


### Fixes

* **makefile:** strip header dashes from make help in C locale ([#17](https://github.com/samzong/confer/issues/17))
* **state:** surface the serde cause when rooms.json cannot be parsed ([#19](https://github.com/samzong/confer/issues/19))


## [0.2.2](https://github.com/samzong/confer/compare/v0.2.1...v0.2.2) (2026-09-26)


### Features

* **mcp:** count execution seats independently of the host ([#6](https://github.com/samzong/confer/issues/6))
* **adapters:** add GitHub Copilot CLI support ([#7](https://github.com/samzong/confer/issues/7))
* **adapters:** add Kimi Code via native ACP ([#8](https://github.com/samzong/confer/issues/8))
* **cli:** show local MCP processes and running seats ([#12](https://github.com/samzong/confer/issues/12))
* **mcp:** require agent when seat sets model or reasoning effort
* **mcp:** return native resume commands for seats
* **adapters:** add Devin for Terminal via the headless CLI bridge ([#14](https://github.com/samzong/confer/issues/14))


### Fixes

* **adapters:** recognize Kimi provider env credentials ([#9](https://github.com/samzong/confer/issues/9))
* **adapters:** scrub inherited ACP_BACKEND from Devin seats ([#15](https://github.com/samzong/confer/issues/15))


### Refactors

* **core:** simplify adapters and delivery coordination ([#10](https://github.com/samzong/confer/issues/10))
* **mcp:** own activity snapshots without durable sync ([#13](https://github.com/samzong/confer/issues/13))


## [0.2.1](https://github.com/samzong/confer/compare/v0.2.0...v0.2.1) (2026-09-07)


### Features

* store room state under XDG_STATE_HOME ([#5](https://github.com/samzong/confer/issues/5))


## [0.2.0](https://github.com/samzong/confer/compare/v0.1.0...v0.2.0) (2026-09-06)


### Fixes

* tighten delivery, seat, and workspace contracts ([#4](https://github.com/samzong/confer/issues/4))


### Performance

* **mcp:** wake waiters on delivery updates ([#2](https://github.com/samzong/confer/issues/2))


### Refactors

* **mcp:** split server responsibilities ([#1](https://github.com/samzong/confer/issues/1))
* **agents:** unify host identity and remove dead handshake
* **adapters:** unify agent execution through acp ([#3](https://github.com/samzong/confer/issues/3))


### Documentation

* **README:** add install command
* **features:** add features


## [0.1.0](https://github.com/samzong/confer/releases/tag/v0.1.0) (2026-09-04)


### Features

* release Confer 0.1.0
* **agents:** add Antigravity and enable full permissions
* **mcp:** add per-seat queues and seat lifecycle


### Refactors

* **mcp:** replace room lifecycle with session-scoped reuse


### Documentation

* move specification under docs
* focus specification on design


