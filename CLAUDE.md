# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Commands

```bash
npm run dev        # Vite dev server (PWA enabled in dev via vite-plugin-pwa)
npm run build      # Production build (terser, manual vendor chunks, drops console.*)
npm run preview    # Preview built bundle
npm test           # Jest (ts-jest, node env) — runs ./tests
npm run typecheck  # vue-tsc --noEmit (same check the PR "Tests" workflow runs)
npx jest path/to/file.test.ts   # Run a single test file
JEST_TZ=Asia/Dubai npx jest src/local/__tests__/routines-api.test.ts src/local/__tests__/routines-recurrence.test.ts src/utils/__tests__/dnd.test.ts   # jest pins TZ=UTC; JEST_TZ runs local-day tests in another zone
npm run format     # Prettier (singleQuote, trailingComma: all, printWidth 80)
npm run test:visual  # Screenshot diff of two builds, local only (not CI); usage in playwright.visual.config.mjs
```

Env: copy `.env.example` to `.env`. The required var is `VITE_API_BASE_URL`. Pusher/ntfy/Telegram vars are needed only if exercising those features.

## Architecture

Vue 3 SPA for the TMGR task manager. Backend is the Java/Spring app in `task-manager/backend-java` (prod runs only Java; Laravel is legacy). Local API: `http://localhost:8080/api/`. Path alias `@/*` → `src/*`.

### Mixed JS/TS by purpose
The codebase splits languages by role — keep this convention when adding files:
- **TypeScript**: `src/actions/tmgr/*` (API layer), `src/composable/*`, `src/utils/*`, `src/types/*`.
- **JavaScript**: `src/router/*`, `src/store/*` (Vuex), `src/mixins/*`, and most `.vue` `<script>` blocks.
- Vue components use **Options API with `defineComponent`**. The Composition API is used inside `setup()` (never `<script setup>`). This is enforced project-wide.

### Data flow: API → Cache → Vuex → Components
The performance layer in `src/utils/` is load-bearing — actions in `src/actions/tmgr/*` are expected to use it:

1. **`requestCache`** (`src/utils/requestCache.ts`) — TTL-keyed, single-flight in-memory cache. Reference data (workspaces, statuses, categories, members) is cached for 5 min; per-task data for ~1 min. **Mutating actions must call `requestCache.invalidate(key | regex)`** or stale data will render. `store.dispatch('logout')` clears the cache. Wrap GETs in `requestCache.getOrFetch(key, fn, { ttl, cache })`: it serves a fresh cached value, otherwise coalesces concurrent identical requests onto a single in-flight Promise (registered synchronously, so there is no miss window for duplicates), then stores the result under `ttl`. Pass `cache: false` to coalesce without persisting.
2. **`$axios`** (`src/plugins/axios.ts`) — single instance with 30s timeout, bearer token from `store.state.token`, one refresh-and-replay on 401 (then `logout`). 5xx errors are not retried: the caller or an explicit UI retry handles them.

### Vuex (root store + modules)
`src/store/index.js` holds auth/session/UI flags; modules live in `src/store/modules/` (`pusher`, `boardFilters`, `featureToggles`). Reference collections are kept **normalized**: `workspaces` + `workspacesById`, `workspaceStatuses` + `workspaceStatusesById`. Prefer the `*ById` lookups and the `currentWorkspace` / `userSettingByKey` getters over scanning arrays.

Modal state is controlled via root mutations: `setCurrentTaskIdForModal`, `setShowCreatingTaskModal`, `closeTaskModal`. The modal stack (`modalStack`, `openModals`) is central — don't manage modal visibility with local refs alone if it competes for ESC/backdrop handling.

`colorScheme` (light/dark) is mirrored to `localStorage` and toggles the `dark` class on `<html>` via the `setColorScheme` mutation.

### Routing
`src/router/index.js` resolves the user's landing page on `/` for logged-in users: it fetches user → workspaces → user feature toggles → workspace feature toggles, then redirects to `/{workspace.code}/{landing}` where `landing` ∈ `list | board | dashboard` (gated by workspace toggles). All app URLs are workspace-scoped: `/:workspace_code/...`.

Route meta flags drive the guard:
- `allowedGuests: true` — public route (login, register, etc.).
- `notOnlyForLoggedUsers: true` — also accessible when authenticated.
- Anything else requires auth and redirects to `Login` when token is missing.

### Real-time & notifications
- `src/store/modules/pusher.js` + `src/store/plugins/pusher.js` — Pusher/Soketi channel subscriptions, paired with the `usePusher` composable.
- `src/store/plugins/ntfy-client.js` and `pusher-beams-client.js` — push notification transports.
- `usePusher`, `useNotifications`, `useNetworkStatus` composables wrap subscription lifecycles.

### Build chunking
`vite.config.ts` defines manual vendor chunks: `vendor-vue`, `vendor-editor` (Editor.js + plugins), `vendor-ui` (Radix/Headless/Lucide), `vendor-utils`, `vendor-markdown`, `vendor-pusher`. When adding a heavy dependency, slot it into the appropriate chunk to avoid bloating the entry. Production strips `console.log/info/debug` via terser.

PWA is configured in `vite.config.ts` with `NetworkFirst` for `/api/*` (5min TTL, 10s network timeout). Fonts (Inter, JetBrains Mono, Quicksand, Instrument Serif) are self-hosted via `@fontsource/*` and excluded from the precache via `globIgnores`. The service worker imports only `clear-private-api-cache.js` (`importScripts` in `pwa/pwaWorkbox.ts`); the Pusher Beams SW is no longer loaded.

## Conventions

- **Don't use `<script setup>`** — the project standardizes on `defineComponent({ setup() { ... } })` for Composition API and Options API otherwise.
- **Don't rename existing methods/fields or do drive-by refactors** — the `.cursorrules` calls this out explicitly; respect existing names even if they look improvable.
- **Don't write comments** unless the *why* is genuinely non-obvious.
- **Dark mode**: every visual change needs the `dark:` variant.
- **shadcn-vue components** live in `src/components/ui/`; brand colors `tmgr-blue`, `tmgr-light-blue`, `tmgr-gray` are defined in `tailwind.config.js`.
- **Workspace context** must be in URLs and API calls — pull `currentWorkspace.code` from the store rather than hardcoding.
- The full style guide (`.cursorrules`) has extensive examples for Options API, Vuex modules, composables, and shadcn usage; consult it for boilerplate but treat the points above as the binding constraints.

## Localization

- UI text goes through vue-i18n keys only: `$t('area.key')` in templates, `t()` from `@/i18n` in code. New copy is
  written in English in `src/locales/en/<area>.json`; other languages are translated from it. Rules, message syntax
  and plural forms: `docs/i18n/README.md`, terms: `docs/i18n/glossary.md`.
- `npm test` runs `src/i18n/__tests__/catalogs.test.ts`: every message compiles, placeholders and plural forms match
  English, every literal key used in `src` exists. A missing translation is not an error (falls back to English).
- Status and category names stored in the database stay English; translate by status type in the UI.

## Desktop releases

- A desktop release is the tag `desktop-vX.Y.Z`; the version must match `src-tauri/tauri.conf.json`,
  `src-tauri/Cargo.toml` and the `tmgr` entry in `src-tauri/Cargo.lock`.
- **Every desktop release needs a changelog.** Before pushing the tag, add a `## X.Y.Z — YYYY-MM-DD` section to
  `src-tauri/CHANGELOG.md` (newest on top): short user-facing bullets — what changed for the user, notable fixes, PR
  numbers only where useful. The release workflow puts that section into the GitHub release and the in-app update
  notes (`latest.json`) and fails if the section is missing.
- Other sessions release too: check `git tag` for the next free version before bumping.

## Cross-Surface Parity

Whenever agent profiles, session creation options/switches (model, approvals/permission cards, rewind/checkpoints, bypass, no-sandbox), folder picker behavior, or Manager Chat capabilities change in ONE entry point, check and keep parity across ALL surfaces:

1. `tmgr run` — interactive menu (`crates/tmgr-cli/src/cmd/runner/menu/`) and CLI flags (`crates/tmgr-cli/src/cmd/runner/mod.rs`)
2. `tmgr attach` — `+ New session`, local & remote (`crates/tmgr-runner/src/attach/newsession.rs`, `crates/tmgr-cli/src/cmd/runner/attach_new.rs`)
3. Desktop Manager Chat — `src/manager/` and `src-tauri/src/manager/`
4. Mobile Manager Chat — `tmgr-dev/mobile` (when applicable)

Gate options by real profile/host capabilities rather than hardcoding a subset of built-in agents; never invent flags or toggles that the underlying CLI/daemon does not support.

## Boilerplate tracking

This project tracks `project-boilerplate-monorepo` via `.boilerplate.json`.
A commit that touches a generic path (see `.boilerplate.json`) is a
candidate to upstream — run the `upstreaming-to-boilerplate` skill or
`/upstream` on it.
