#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

if [[ -f .env.desktop-signing ]]; then
	set -a
	source .env.desktop-signing
	set +a
fi

for var in APPLE_SIGNING_IDENTITY APPLE_API_ISSUER APPLE_API_KEY APPLE_API_KEY_PATH APPLE_ID APPLE_PASSWORD APPLE_TEAM_ID; do
	[[ -z "${!var:-}" ]] && unset "$var"
done

if [[ -z "${APPLE_SIGNING_IDENTITY:-}" ]]; then
	APPLE_SIGNING_IDENTITY="$(security find-identity -v -p codesigning | grep -o '"Developer ID Application[^"]*"' | head -1 | tr -d '"' || true)"
	export APPLE_SIGNING_IDENTITY
fi

if [[ -z "${APPLE_SIGNING_IDENTITY}" ]]; then
	echo "No Developer ID Application identity found; the app will be unsigned." >&2
fi

if [[ "$(uname -s)" == "Darwin" ]]; then
	WIDGET_SIGN_IDENTITY="${APPLE_SIGNING_IDENTITY:--}" bash scripts/build-widget.sh
fi

UPDATER_KEY="${TAURI_UPDATER_KEY_FILE:-$HOME/.tauri/tmgr-updater.key}"
if [[ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" && -f "$UPDATER_KEY" ]]; then
	export TAURI_SIGNING_PRIVATE_KEY="$(cat "$UPDATER_KEY")"
	[[ -f "$UPDATER_KEY.password" ]] && export TAURI_SIGNING_PRIVATE_KEY_PASSWORD="$(cat "$UPDATER_KEY.password")"
fi

extra_args=()
if [[ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]]; then
	echo "No updater signing key; building without update artifacts." >&2
	extra_args+=(--config '{"bundle":{"createUpdaterArtifacts":false}}')
fi

case "$(uname -s)-$(uname -m)" in
	Darwin-arm64) cli_build=aarch64-apple-darwin; cli_name=aarch64-apple-darwin ;;
	Linux-x86_64) cli_build=x86_64-unknown-linux-musl; cli_name=x86_64-unknown-linux-gnu ;;
	Linux-aarch64) cli_build=aarch64-unknown-linux-musl; cli_name=aarch64-unknown-linux-gnu ;;
	*) cli_build=""; cli_name="" ;;
esac
if [[ -n "$cli_build" ]]; then
	rustup target add "$cli_build"
	TMGR_BUILD_COMMIT="${TMGR_BUILD_COMMIT:-$(git rev-parse HEAD)}" \
		cargo build --release --locked -p tmgr-cli --features runner --target "$cli_build"
	mkdir -p src-tauri/binaries
	cp "${CARGO_TARGET_DIR:-target}/$cli_build/release/tmgr" "src-tauri/binaries/tmgr-cli-$cli_name"
	"src-tauri/binaries/tmgr-cli-$cli_name" --version
	extra_args+=(--config src-tauri/tauri.cli-sidecar.conf.json)
else
	echo "No bundled CLI for this host; building the app without it." >&2
fi

CI="${CI:-true}" npx tauri build ${extra_args[@]+"${extra_args[@]}"} "$@"
