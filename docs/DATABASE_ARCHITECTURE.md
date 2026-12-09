# Database architecture

Audit date: 2026-10-30. This describes the checked-in SQL and Rust queries. Existing databases and SQL files were not modified during the audit.

Follow-up: [LIVE_SERVER_VALIDATION.md](LIVE_SERVER_VALIDATION.md) supersedes the original offline audit boundary. Existing services were started after verified cold/logical backups; a dedicated account/character was added for validation. Full selected original account/character records and all existing world data INSERTs compare unchanged. No schema/bootstrap/content import was applied.

## Three logical databases

| Logical role | Default physical name | Configuration | Current responsibilities |
|---|---|---|---|
| auth | `rcore_auth` | `LoginDatabaseInfo` | Accounts, password verifiers, bans, GM access, realm list/counts, one-time auth-to-world key, realm status and uptime. |
| characters | `rcore_characters` | `CharacterDatabaseInfo` | Character identity/position/stats, Rappelz extras in settings, inventory and equipped items. |
| world | `rcore_world` | `WorldDatabaseInfo` | Imported item/creature/quest/location templates, NPC shops, NPC/monster placements. |

The three names remain configurable; the logical separation is already present. `shared/rz-database` uses `sqlx` MySQL pools. The auth service needs the login database; the world service opens all three. Configuration follows `host;port;user;password;database`, with `AC_*` environment overrides. See `shared/rz-common/src/config.rs` and the distributed configuration files. Connection credentials are deliberately omitted here.

## SQL inventory and provenance

Fresh file/statement counts under `sql/base`:

| Directory | `.sql` files | `CREATE TABLE` | `DROP TABLE` | `INSERT INTO` statements |
|---|---:|---:|---:|---:|
| `db_auth` | 22 | 22 | 22 | 8 |
| `db_characters` | 108 | 108 | 108 | 8 |
| `db_world` | 309 | 309 | 309 | 0 |
| Total | 439 | 439 | 439 | 16 |

There are two additional SQL files under `sql/`: `create/create_mysql.sql`, and `custom/db_auth/0001_rappelzcore_realmlist.sql`. The latter updates the existing realm 1 entry, including world port 4514; it does not add a table. Its `gamebuild = 10360` is configuration data and must not be used as proof of this executable's actual wire version.

The README identifies upstream AzerothCore commit `3179ea3`. GitHub resolves it to [`3179ea3cc7483b885bd49e608728d6f439d47bdf`](https://github.com/azerothcore/azerothcore-wotlk/commit/3179ea3cc7483b885bd49e608728d6f439d47bdf), committed on 2026-10-25. A fresh sample comparison found exact text equality after newline normalization for upstream/local `db_auth/account.sql` and `db_characters/characters.sql`. `db_world/item_template.sql` matched after removing upstream INSERT statements using the importer's transformation. This corroborates the stated origin for three samples; all 439 files were not compared against upstream.

`tools/sql/import_acore_schema.js` copies auth/characters dumps, strips `updates` data, and strips world INSERTs. `tools/sql/import_all.sh` loads base dumps followed by custom SQL. These are initialization/import tools: base dumps contain DROP TABLE statements and must not be treated as incremental upgrades to a populated database.

## Authentication storage versus wire protocol

`shared/rz-database/src/srp6.rs` implements a 32-byte salted verifier using generator 7, the AzerothCore modulus, SHA-1, little-endian integer conversion and normalized credentials. Tests cover registration/checking, bad passwords and case normalization. They are not an independent cross-implementation interoperability test.

The Rappelz client does **not** perform a WoW SRP challenge/proof exchange. `rz-proto/secure.rs` and `authserver` exchange an RSA-protected AES key/IV, decrypt the submitted password, and recompute/check the stored verifier. Realm selection writes a 40-byte `account.session_key` whose first eight bytes hold the Rappelz one-time key. `worldserver/session.rs` checks those eight bytes and clears the stored key. See [NETWORK_PROTOCOL.md](NETWORK_PROTOCOL.md).

## Current gameplay mappings

| Rappelz data | Existing storage and convention |
|---|---|
| Character race, base class, sex, level, XP, rupees, HP/MP, position | `characters`; MP uses `power1`, sex uses the local gender conversion. |
| Exact job, job level, JP, layer, appearance/model fields | `character_settings`, `source = 'rappelz'`, a `key=value;...` serialization. |
| Learned skill base levels | Existing Rappelz settings keys `learned_skill_<positive-id>`, canonical IDs and levels 1–50, bounded to 512 entries. |
| Client settings sent by TS_CS_SET_PROPERTY (quick slots, key maps, format version) | `character_account_data`, as AzerothCore stores what the WoW client uploads: `client_info` → type 1, `current_key` → 3, `saved_key` → 5, `quick_slot` → 6. `data` keeps the client's bytes, `time` is the write time ([settings_protocol.md](re/settings_protocol.md)). |
| Items and ownership | `item_instance` joined through `character_inventory`. |
| Equipment versus bag | Local convention: `bag = 0`, slots 0–27 are Rappelz worn slots; slots 28 and above are bag positions. This is not WoW inventory behavior. |
| Monsters and NPCs | `creature_template`; NPC entries are `1_000_000 + NpcResource id` to avoid overlapping Rappelz IDs. Placements use `creature`, currently map 0. |
| NPC shops | `npc_vendor`, using the offset NPC entry. |
| Quests and teleport locations | `quest_template` and `game_tele` generated from selected DBC fields. |

The [layer validation](LAYER_VALIDATION.md) exposed that saving a character omitted its live layer. `Session::save` now copies it into the existing Rappelz settings `layer` key and also retains live z in `position_z`. Actual logout to the lobby and character re-entry confirmed layer 1 persisted. This required no schema migration or content import; all pre-cycle character/settings records and world data compare unchanged.

[Player groups](PARTY_VALIDATION.md) are ephemeral world state; they add no database tables or settings. Logout/disconnect/restart clears membership and pending invitations. Shared rewards and persistent groups remain future work. Ground-drop requests now retain inventory items while world loot is absent; intentional erasure remains separate. The group cycle's selected pre-existing records through ID/GUID 13 and all world INSERTs compare unchanged.

[Skill learning](SKILL_LEARNING_VALIDATION.md) stores JP and learned levels together through the existing character-save SQL transaction. A candidate snapshot copies live position/layer/vitals; memory and success packets update only after SQL commit. A failed-commit regression preserves JP, skills and the prior snapshot. Invalid stored skill keys/values fail closed. No table/import/migration was needed; all pre-cycle character/account records through 15, items through 4, world INSERTs and installed WTF hashes compare unchanged. New GM-0 fixtures 16/17 remain with their final learned state.

[Local skill casting](SKILL_CASTING_VALIDATION.md) changes live MP and uses existing character autosave/logout snapshots. Learned levels/JP still use the existing transaction. Pending casts and bounded GUID/group cooldowns live in the world process: character-lobby re-entry preserves recharge, worldserver restart does not. There is no new table, import or per-cast SQL durability claim. Records through character/account 17, items through 4, world INSERTs and installed WTF compare unchanged; new fixtures 18/19 retain the final MP/learned state.

[Corpse absorption](SKILL_CORPSE_VALIDATION.md) adds only in-memory consumed/death-generation state. Original spawn death times and respawn rows are retained; consumption does not award XP/JP or delete database creatures. Isolated archive-derived companion DBCs are additive resources, not a schema/content import. All pre-cycle records through character/account 19, items through 4, world INSERTs and installed WTF compare unchanged. New ordinary fixtures 20/21 retain their real three-kill rewards and final vitals.

`rz-dbimport` reads `DataDir/dbc` and writes SQL for item templates, monster templates, NPC templates/placements, quests and world locations. Its generated SQL contains DELETE statements for those imported datasets; `--apply` is a data replacement/import operation, not a schema migration. Do not apply it to existing production data without reviewing the output and import behavior. This audit did not run it.

Character names currently inherit the 12-character schema limit. Rust storage also uses narrow numeric types, including `u8` level and `u32` rupees/XP; faithful late-game Rappelz limits need explicit evaluation. The settings blob is suitable for the existing small extras, but full pet, skill-casting/job-growth, quest-progress, party/guild, trade/economy and instance persistence are not established by the mere presence of WoW tables. Add explicit Rappelz extension tables/migrations when their semantics require them, preserving existing data.

## Validation boundary and next work

Historical files under `client-data` include MariaDB system/table files, generated imports, and server/bot logs from 2026-10-25/26. Logs show prior local auth/world sessions and a MariaDB 13.0.2 listener on port 3310. At this audit's process/listener check, no MariaDB process or listener on 3306/3310 was found; no live SQL queries, data import or database restart were performed. Historical logs do not prove the current schema state or every README claim.

The current development session's compilation/test results belong in [DEVELOPMENT_STATUS.md](DEVELOPMENT_STATUS.md). Next database work should establish reproducible integration fixtures, verifier vectors against upstream, migration tracking, and typed Rappelz persistence where generic settings cease to be adequate. Preserve the imported baseline and never use a fresh bootstrap import as an upgrade.

[Two-client ground validation](TERRAIN_RENDERING_VALIDATION.md) changes only client rendering/cache and test tooling. It preserves all selected existing records through account/character 21, items through 4, world INSERTs and installed WTF files (9/9 checks). New GM-0 fixtures 22/23 use ordinary login/movement/logout, return home and retain initial stats/settings. No server behavior, schema, content import or old fixture reset is needed.

[Warm terrain streaming](TERRAIN_STREAMING_VALIDATION.md) preserves selected existing account/character records through 23, items through 4, world INSERTs and installed WTF (9/9 checks). New ordinary fixtures 24/25 perform real camera/movement runs and return home with unchanged stats/settings. CPU/GPU caches add no database fields, server changes or asset imports.

[Background cold terrain blending](TERRAIN_COLD_VALIDATION.md) preserves selected existing account/character records through 25, items through 4, world INSERTs and installed WTF (9/9 checks). New ordinary fixtures 26/27 return home and save unchanged stats/settings. The worker owns no database/network/graphics resources and adds no server/schema/asset changes.

[Native terrain cancellation/reconnection](TERRAIN_CANCELLATION_VALIDATION.md) preserves selected account/character records through 27, items through 4, world INSERTs and installed WTF (9/9 checks). New GM-0 fixtures 28/29 use normal lobby and actual TCP cleanup/reauthentication; both save unchanged stats/settings/positions offline. Existing EOF save/visibility cleanup is reused, with no server/schema change or old fixture reset.

[Terrain WARP/map changes](TERRAIN_WARP_VALIDATION.md) preserve selected existing accounts/characters through 29, items through 4, all world INSERTs and installed WTF (9/9 checks). Only new fixtures 30/31 receive temporary GM-1 permission for the existing `.go` command; both return home, save offline with unchanged stats/settings, and have GM-0 restored. The full pre-run SQL backup is retained locally. No server/schema/asset migration is needed.

[Stalled/reset TCP terrain validation](TERRAIN_NETWORK_VALIDATION.md) preserves selected original accounts/characters through 31, items through 4, all world INSERTs and installed WTF (9/9 checks). New fixtures 32/33 stay GM-0 throughout, return unchanged and save offline through the existing remote-socket-error/EOF and normal logout paths. The real server/database remain running; no schema, gameplay-data or original-asset changes are made. A fresh full SQL backup is retained locally.

[Forced worldserver restart](TERRAIN_RESTART_VALIDATION.md) uses copied auth/character/world schemas on a separate MariaDB instance. Original selected records through 33, items/world/WTF pass 9 preservation checks; copied pre-existing content passes 8. Characters 34/35 and sentinels 36/37 exist only in the clone. Successful listener binding now precedes online cleanup/realm publication; startup clears only accounts marked with the current realm, preserving another realm sentinel. The character database resets its stale online flags as before. A competing same-port start cannot clear live session flags or population. These changes add no schema fields or content import, and do not establish unsaved gameplay durability after crash.

[Moving combatants during restart](GAMEPLAY_RESTART_VALIDATION.md) verifies a genuine saveall checkpoint after movement, reads the same durable profiles while the server is dead and restores them after restart. Live unsaved movement/damage rolls back by design. A new cooperative kill yields owner EXP 5/JP 3; normal lobby saves preserve those totals, moved coordinates and actual health on third entry. Only clone-only 34/35 change; selected original records through 33 and world/WTF pass 9 checks, copied pre-existing content passes 8. No schema or backend save/reward semantics change. The subsequent [interrupted-save regression](SAVE_ROLLBACK_VALIDATION.md) verifies atomic rollback of two real character UPDATE/settings REPLACE transactions at process death, including dirty-read partial state and committed-reader isolation. A fresh reward then persists through normal save/re-entry. Notification-time durability and exactly-once reward journaling remain unimplemented; MariaDB/host failure is not covered. No save/schema change was needed.

## Reward commit before notification, 2026-10-31

[Durable reward validation](REWARD_DURABILITY_VALIDATION.md) moves the existing transactional character save into reward handling, before in-memory progress and success packets. The candidate includes EXP/JP/money/level and level-up HP/MP; existing extra keys remain intact. SQL failure detaches the session without a later stale save because a COMMIT connection error can be ambiguous. No table or migration is added. Two clients verify a real blocked reward write, no premature notification, full private 5/3 commit and retention after worldserver process death/restart/third login, without a later manual save. The previous server fails the same native control. Original 9 / copied-content 8 preservation checks pass. Database/host crash durability and exactly-once reward/death journaling remain unverified.

## Positive currency and level-up crash retention, 2026-10-31

[Native money/level validation](MONEY_LEVEL_RESTART_VALIDATION.md) verifies that the existing reward transaction saves level 3, remaining EXP 4, JP 10, wallet 1014 and full 140/70 vitals after a real kill from level 2/799 EXP/7 JP/1000 money. Two clients retain exact values through actual process death, restart and third entry; the witness keeps its own wallet 2000 and level 1. A single new creature 1499 is added only to the isolated clone, using unchanged monster 651 data; all copied pre-existing world INSERTs remain exact and the new row is separately checked. Original 9 / clone 9 preservation checks pass. No reward/schema/formula change or production content import is added.

## Actual MariaDB process recovery, 2026-10-31

[Database-restart validation](DATABASE_RESTART_VALIDATION.md) force-kills only an owned isolated MariaDB process while the same world/auth processes remain alive. Durable settings are read as flush-at-commit 1, doublewrite ON and force-recovery 0. A prior complete level/currency reward survives; a second real reward UPDATE blocked at settings REPLACE is recovered/undone on the same retained data directory, with no repair UPDATE or reimport. SQL profiles retain level 3, EXP 4, JP 10, money 1009, 140/70. Uncommitted EXP 9/money 1020 and intended JP 13 never become a published gain. Failed character saves detach instead of retaining a ghost sender/player or issuing stale cleanup saves; writer closure precedes a two-second best-effort auth cleanup. Online flags may be stale during outage; ordinary reauthentication/final saves restore the new fixtures, while the other-realm sentinel stays 2 until explicitly restored. No schema/migration is added. Original 9 / clone 9 checks pass. Whole-host power/storage failure, reward/death journaling and ambiguous successful commits remain unverified.

## Successful COMMIT with lost confirmation, 2026-10-31

[Lost-COMMIT-confirmation validation](COMMIT_CONFIRMATION_VALIDATION.md) correlates a real waiting reward transaction to its actual COMMIT and successful SQL OK on a bounded isolated loopback character-pool relay. Direct SQL already reads level 3, EXP 4, JP 10, money 1013 and 140/70 while the native owner still has its old progress. Discarding the OK makes COMMIT return an error; the existing uncertainty guard detaches without overwriting the durable candidate. Reentry and later normal saves retain the complete gain without duplication. The witness uses its healthy connection for ordinary lobby/reentry, preserving private progress and real saved vitals. Database/auth/world processes stay alive; no production schema/query change is added. Original 9 / clone 9 preservation checks pass. This covers a confirmed backend COMMIT with lost response; general exactly-once death/loot journaling, replay, whole-host/storage failure and distributed writers remain separate.

## Late skill observers, 2026-10-31

[Late-observer validation](LATE_CAST_VALIDATION.md) changes only in-memory cast audience membership. Original 9 / clone 9 preservation checks pass; no schema, query, asset or progression formula changes. New cloned GM-0 fixtures 34/35 retain their exact learned settings, normal saved vitals/positions and private wallets; only the owner receives EXP 10/JP 6 and money 1023 from two real kills. Additional spawn 1499 uses unchanged monster data while all copied old world INSERTs remain exact. Cooldowns remain process-local; restart persistence is separate work.

## Current-job progression, 2026-10-31

[Recovered archive progression](JOB_PROGRESSION_VALIDATION.md) supplies typed resource companions, without changing SQL schemas or reinterpreting existing character EXP. JP and current JLV already use `character_settings` keys `jp`/`jlv`. A current-job purchase builds a complete owned snapshot and commits both in the existing single transaction before memory/success packets. Failed SQL detaches without stale retry. Snapshots from removed/replaced world owners are now rejected by save/learn/reward paths. Two native clients plus four independent SQL gates retain owner JLV3/JP0, witness JLV1/JP0, and exact original XP/money/vitals/positions/unrelated settings after reentry. Original 9 / copied-content 8 preservation checks pass; no new world content or migration is used. Resource EXP is i64/cumulative in the pinned reference; current SQL XP remains the historical remaining/u32 model pending an explicit migration policy.

[Authoritative character stats](CHARACTER_STATS_VALIDATION.md) adds only in-memory configured movement speed and a private packet/UI/Lua projection of actual current combat fields. No SQL table, field, migration, XP reinterpretation or stat persistence is added; values are derived again on login from the existing provisional entity rules. Direct cloned SQL before combat, after normal lobby saves and after final logout confirms owner level3/EXP4/JP10/money1012/140–70 and unchanged witness level1/0–0/money2000/100–50, positions and unrelated settings. Original9/clone9 preservation checks pass, with only one exact additive cloned spawn1499. Initial services and their original world image remain unchanged.
