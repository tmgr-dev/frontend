default:
    @just --list

check-fast:
    ./node_modules/.bin/prettier . --check
    npm run typecheck
    cargo metadata --manifest-path src-tauri/Cargo.toml --locked --format-version 1 > /dev/null
    cargo fmt --all --check
