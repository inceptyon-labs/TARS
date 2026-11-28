# PRD: 1Password-backed keys and secrets

**Status:** proposed (2026-11-27). Nothing built yet. The 1Password side already exists: every
`.env` in `~/Development` and every Uranus service `.env` was moved into 1Password on
2026-11-26/27 by `~/bin/env2op`, and this PRD has TARS adopt that layout instead of inventing its
own.

---

## 1. Problem

TARS keeps secrets in its own store: 11 AI provider keys (`api_keys`), 27 project secrets
(`project_secrets`) and 2 developer credentials (`developer_credentials`) in `~/.tars/tars.db`,
AES-256-GCM encrypted with a master key in the macOS Keychain (`crates/tars-core/src/crypto.rs`).
The crypto is sound, but:

- **Two stores.** The same keys now live in 1Password too (Anthropic, OpenAI, Gemini, DeepSeek
  and the rest), so rotating a key means two edits, and they drift.
- **No user presence.** Any time the app runs, it can decrypt everything without a prompt; no
  audit trail, no sync, backup only through TARS's own passphrase export.
- **Debug builds use a public key.** `local_dev_master_key()` derives the key from constants in
  the repo, and debug builds write to the same `~/.tars/tars.db` as release builds
  (`apps/tars-desktop/src-tauri/src/state.rs` `get_data_dir()`). A secret added while running
  `bun run tauri dev` is effectively plaintext. (No such rows today: all 40 decrypt only with the
  Keychain key.)
- **Repo env is invisible.** TARS shows a project's Claude config but not what secrets the
  project runs with, now that those are `op://` references in `env.op` / `dev.vars.op` templates.

## 2. Goal

1Password is the only store. TARS is the place to see and manage it: everything it does today
for keys and secrets keeps working, backed by 1Password items, plus a per-project view of the
env templates and the Uranus service env documents.

Non-goals: service accounts, CI secrets, Cloudflare/Supabase secret sync, replacing the
1Password app. TARS never needs a 1Password credential of its own.

## 3. The layout TARS adopts (already in the vault)

Vault `Dev` unless noted. Item ids are stable; titles are for people.

| What | 1Password item | Reference used in templates |
|---|---|---|
| Third-party API key (one per distinct value) | API Credential titled `<Provider> · main` (or `· <repo>` for a second key); value in field `credential`; tags `env2op`, `provider:<slug>`, `repo:<name>` per user | `op://Dev/<id>/credential` |
| Everything else a repo uses | Secure Note titled `<repo>`; one section per env file (label = relative path, id = slug), plus section `common` for values shared by several of the repo's files; tags `env2op`, `repo:<name>` | `op://Dev/<id>/<section-id>/<KEY>` |
| A Uranus service's box `.env` | Document titled `uranus · <name> .env`, byte-for-byte, provider keys inside it written as `{{ op://Dev/<id>/credential }}`; tags `uranus`, `repo:<name>` | resolved by `~/bin/deploy` |
| Unattended jobs | Vault `Automation`, read by a service account (napkinproofs only today) | `op://Automation/...` |

Local state written by env2op that TARS should read, not duplicate:

- `~/.config/env2op/manifest.json`: provider items by sha256 of their value, project items by repo.
- `~/.config/env2op/uranus.json`: Uranus service name to document id.
- Templates in each repo: `env.op`, `dev.vars.op`, `env.production.op`, ... (a `.env*` file's name
  without the leading dot, plus `.op`). Lines are `KEY=op://...`, `KEY=` (empty literal) or
  comments.

## 4. Mechanics

All 1Password access goes through the `op` CLI from the Rust backend, exactly as env2op does. It
uses the 1Password app's desktop integration, so the first call in a session asks for Touch ID
and TARS holds no token.

| Operation | Command | Notes |
|---|---|---|
| List items | `op item list --vault Dev --tags ... --format json` | titles, ids, tags; no values |
| Read one value | `op read op://Dev/<id>/credential` | backend memory only |
| Read item metadata | `op item get <id> --format json` | **returns values**: strip every `value` before anything leaves the backend |
| Create | `op item create --vault Dev --format json -` with the item JSON on stdin | never `field=value` arguments (visible to other processes) |
| Edit | `op item edit <id> --template=<fifo>`: write the edited JSON into a named pipe (`mkfifo -m 600` in a `0700` temp dir) | tested 2026-11-27; `--template=/dev/stdin` does **not** work, and a regular temp file would put the value on disk |
| Documents | `op document get <id>` (stdout), `op document edit <id> -` (stdin) | Uranus env |
| Delete | `op item delete <id> --archive` (recoverable from the archive) | confirm in UI |

Rules:

- Values reach the webview only for an explicit reveal or copy, as `reveal_api_key` does today
  (`apps/tars-desktop/src-tauri/src/commands/api_keys.rs`). List, summary and metadata
  responses never carry values.
- Validation, model refresh and balance checks read the key into backend memory, call the
  provider, and drop it. Nothing is cached.
- Cache titles, ids, tags, field names and template parses in memory or `tars.db`; never values.
- 1Password locked or not installed: show a locked state with a retry; nothing falls back to a
  local copy.
- Every `op` failure message passes through a redactor before it reaches the UI or a log (env2op
  does the same: replace any value it read with `<redacted>`).

## 5. Data model changes

- `api_keys`: add `op_item_id TEXT`; after migration `encrypted_key` and `nonce` are NULL. Keep
  `provider_id`, `label`, `last_validated_at`, `last_valid`, `balance_json`, timestamps.
- `project_secrets`: add `op_item_id`, `op_section_id`, `op_field`; drop the encrypted columns
  after migration.
- `developer_credentials`: add `op_item_id` (+ `op_field` or document); file-like credentials
  (App Store Connect `.p8`, Play service-account JSON) become 1Password Documents.
- Remove `crypto.rs`, the Keychain master key (`com.tars.desktop` / `master-key`) and the
  portable-backup secret export in `app_data_backup.rs` once nothing encrypted remains. Backups
  then carry only ids.

## 6. Functional requirements

### 6.1 AI Keys page (`src/pages/ApiKeysPage.tsx`, `ApiKeyProviderCard.tsx`, `AddApiKeyDialog.tsx`)

- Lists provider items (API Credential, tag `provider:<slug>`), grouped by provider as today,
  with the label taken from the title after ` · `.
- Add key: creates `<Provider> · <label>` with the env2op tags and records its sha256 in the
  env2op manifest so later imports reuse it. Refuse a duplicate title.
- Replace key (rotate): edits `credential` in place. Every repo template that points at the item
  picks up the new value on its next run; the UI says so and lists those repos (from the item's
  `repo:` tags and a template scan).
- Validate, models, balances: unchanged behavior, value read per call.
- Delete: blocked while any template references the item; shows which.

### 6.2 Project secrets (`ProjectSecretsPanel.tsx`, `commands/metadata.rs`)

- Secrets become fields in the project's Secure Note, in a section `tars` (created on first use).
- Same list / add / edit / delete / reveal flows.

### 6.3 Project env view (new, on the project page)

- Finds the project's `*.op` templates (repo root and subfolders, skipping `node_modules`,
  `.git`, build output) and parses them.
- Table per template: variable, kind (provider key, project value, empty literal, literal),
  target item title, `<section>/<field>`, and whether the reference resolves (one batched check;
  report broken references without reading values).
- Actions, each updating 1Password and the template together, with TARS's existing diff
  preview, backup and rollback for the template file:
  - edit a value (project fields only; provider keys go through 6.1)
  - repoint a variable to another item, e.g. memento's `ANTHROPIC_API_KEY` from
    `Anthropic · memento` to `Anthropic · main`
  - add a variable (new field in the project item + template line)
  - remove a variable (template line; field deleted when no template uses it)
- Shows how to run the project (`opr <cmd>`, `opr -c` for wrangler) as copyable text; TARS
  doesn't run dev servers.

### 6.4 Uranus services (new, Settings or a Uranus tab)

- Lists services from `~/.config/env2op/uranus.json` with their document's last-modified date.
- Opens a document in an editor (values visible, it's the user's own screen), saves back with
  `op document edit`, then offers "Deploy env" which runs `deploy --up <name>` and streams its
  output. The box refuses a hand-edited `.env`, so this is the supported edit path.
- Shows which provider items each document references.

### 6.5 Developer credentials (`DeveloperPage.tsx`, `commands/developer.rs`)

- Same list / add / link-to-app-target flows backed by 1Password.
- `materialize_developer_credential_file` keeps working for tools that need a file path
  (fastlane): it reads the document into a `0600` file as today; consider writing into a named
  pipe or a temp dir that is removed when the command finishes.

### 6.6 One-time migration

A "Move to 1Password" action, run once, idempotent, resumable:

1. For each `api_keys` row: decrypt in-process, sha256 the value, and if the env2op manifest
   already has a provider item with that hash, link to it; otherwise create
   `<Provider> · <label>`. Record `op_item_id`.
2. For each `project_secrets` row: find or create the repo's project item (manifest `projects`),
   add the field in section `tars`, record the reference.
3. For each `developer_credentials` row: create an API Credential or a Document.
4. Verify every migrated value by reading it back and comparing hashes in memory. Only then clear
   the encrypted columns. Report counts, never values.
5. After the user confirms, delete the Keychain master key.

Values go from decrypt straight into `op` stdin; they never touch the webview, logs or disk.

### 6.7 Debug-build key (fix now, independent of the rest)

Until `crypto.rs` is gone, debug builds must not write encrypted rows into the release database:
give debug builds their own data dir (`~/.tars-dev/`), or make `TARS_USE_SYSTEM_KEYRING=1`
the debug default. The first is simpler and also keeps dev experiments out of real data.

### 6.8 Agents and MCP

TARS has no MCP server today (`crates/tars-cli/src/commands/mcp.rs` manages other servers'
configs). If one is added, it exposes names, item titles and `op://` references only, never a
value, and never an endpoint that resolves one.

## 7. UX

- One 1Password status chip in the header: unlocked / locked (retry) / `op` missing (link to
  install). Pages that need it show the locked state inline instead of erroring.
- Masked values everywhere; reveal and copy are explicit and per field, and behave as they do
  today.
- Rotation and repoint show the list of affected repos and Uranus services before saving.

## 8. Design decisions

- **`op` CLI, not a stored token.** Desktop integration gives Touch ID and an audit trail for
  free and keeps TARS credential-free; env2op already proved the command set.
- **Adopt env2op's layout.** Items, titles, tags and the manifest already exist: 33 provider
  items, 19 project notes and 24 Uranus documents in `Dev`. TARS and env2op must stay interoperable: either can create an item
  the other later reuses by hash.
- **No local value cache.** Every read is live; the cost is ~0.5–1 s per `op` call, so batch
  where possible and cache metadata.
- **Named pipe for edits.** The only tested way to edit an item without the value appearing in
  process arguments or on disk.

## 9. Gotchas (from the env2op migration)

- `op item get --format json` includes values. Strip them in the backend, always.
- `op inject` needs `{{ op://... }}`; `op run --env-file` takes bare `op://` references.
- `op run` masks known values in output, best effort only. Don't rely on it.
- A service account can't read the Private vault, and individual accounts are capped at 1,000
  service-account requests a day.
- Some repos have `.dev.vars` as a symlink to `.env` (gulfcoasthackers did).
- Claude Code settings deny reading `.env*` and `.dev.vars*`; templates are named so they
  aren't covered.

## 10. Acceptance criteria

1. With 1Password locked, every key and secret surface shows the locked state and nothing reads
   from `tars.db` ciphertext.
2. The AI Keys page lists the same keys as before migration, now from provider items; validate,
   models and balances work; rotating Anthropic · main changes the value every template that
   references it resolves to (`opr` in lensing shows the new key's hash).
3. No Tauri command except reveal/copy returns a value (checked by a test that inspects every
   command's response type).
4. Migration moves all 40 secrets, verifies each by hash, clears the ciphertext, and a second run
   does nothing.
5. The project env view for gulfcoasthackers shows all seven templates with every reference
   resolving, and a repoint shows a diff before writing.
6. Editing a Uranus document and pressing "Deploy env" ends with `env <name>: changed [...]` in
   the deploy output and the service healthy.
7. A debug build writes nothing to `~/.tars/`.
8. `grep -r 'encrypt\|decrypt' crates/tars-core/src` finds nothing outside migration code, and
   the Keychain master key is gone after confirmation.

## 11. Open questions

- Should TARS eventually replace `env2op` and `opr`, or call them? (Consolidation argues for one
  tool; the CLIs are useful from a terminal and from Claude sessions.)
- Keep the old encrypted tables read-only for one release as a fallback, or drop them right after
  a verified migration?
- Should the project env view also cover the exceptions left as plain files (gargantua's
  `.env.release`, the Flutter-bundled `.env` files) as read-only rows?
