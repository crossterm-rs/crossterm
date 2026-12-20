# These recipes are shortcuts for local development. The GitHub Actions workflows remain the
# source of truth for required CI policy.

manifest := read("Cargo.toml")

raw_msrv := replace_regex(manifest, '(?ms)\A.*?^[ \t]*rust-version[ \t]*=[ \t]*"([^"]+)".*\z', '$1')

msrv_version := if raw_msrv == manifest { error("Cargo.toml must define rust-version") } else { raw_msrv }

# List the available local checks.
default:
    @just --list

# Run the required checks for the current operating system.
ci: format typos clippy docs doctest test msrv features package dependency-policy workflow-integrity

# Check Rust formatting.
format:
    cargo fmt --all -- --check

# Apply formatting, including optional nightly comment and Rustdoc code formatting.
format-nightly:
    cargo +nightly fmt --all

# Check spelling. typos only auto-discovers config in the repo root, so pass it explicitly.
typos:
    typos --config .config/typos.toml

# Check stable Rust warnings.
clippy:
    cargo clippy --locked --all-targets --all-features -- -D warnings

# Check generated documentation and links.
[env("RUSTDOCFLAGS", "-D warnings")]
docs:
    cargo doc --locked --all-features --no-deps

# Run documentation tests.
doctest:
    cargo test --locked --doc --all-features

# Run the main test suite.
test:
    cargo test --locked --all-targets --all-features -- --test-threads 1

# Check both configurations covered by the minimum supported Rust version.
msrv:
    rustup run {{ msrv_version }} cargo check --locked --lib --no-default-features
    rustup run {{ msrv_version }} cargo check --locked --lib --all-features

# Test and lint the deliberate Unix feature compatibility points, including doctests.
[unix]
features:
    cargo test --locked --lib -- --test-threads 1
    cargo test --locked --lib --features serde -- --test-threads 1
    cargo test --locked --lib --features event-stream,events -- --test-threads 1
    cargo test --locked --lib --no-default-features -- --test-threads 1
    cargo test --locked --lib --no-default-features --features events -- --test-threads 1
    cargo test --locked --lib --no-default-features \
        --features events,event-stream,use-dev-tty,bracketed-paste \
        -- --test-threads 1
    cargo test --locked --doc
    cargo test --locked --doc --features serde
    cargo test --locked --doc --features event-stream,events
    cargo test --locked --doc --no-default-features
    cargo test --locked --doc --no-default-features --features events
    cargo test --locked --doc --no-default-features \
        --features events,event-stream,use-dev-tty,bracketed-paste
    cargo clippy --locked --all-targets -- -D warnings
    cargo clippy --locked --all-targets --features serde -- -D warnings
    cargo clippy --locked --all-targets --features event-stream,events -- -D warnings
    cargo clippy --locked --all-targets --no-default-features -- -D warnings
    cargo clippy --locked --all-targets --no-default-features --features events -- -D warnings
    cargo clippy --locked --all-targets --no-default-features \
        --features events,event-stream,use-dev-tty,bracketed-paste \
        -- -D warnings

# Test and lint the supported Windows feature compatibility points, including doctests.
[windows]
features:
    cargo test --locked --lib --no-default-features -- --test-threads 1
    cargo test --locked --lib --no-default-features --features events -- --test-threads 1
    cargo test --locked --doc --no-default-features
    cargo test --locked --doc --no-default-features --features events
    cargo clippy --locked --all-targets --no-default-features -- -D warnings
    cargo clippy --locked --all-targets --no-default-features --features events -- -D warnings

# Check the library for the WASI targets.
# Needs `rustup target add wasm32-wasip1 wasm32-wasip1-threads`.
wasi:
    cargo clippy --locked --lib --target wasm32-wasip1 -- -D warnings
    cargo clippy --locked --lib --target wasm32-wasip1 --no-default-features -- -D warnings
    cargo clippy --locked --lib --target wasm32-wasip1-threads -- -D warnings
    cargo clippy --locked --lib --target wasm32-wasip1-threads --no-default-features -- -D warnings

# Verify package contents while allowing the local changes under review. CI checks VCS cleanliness.
package:
    cargo package --locked --allow-dirty

# Check dependency advisories, licenses, and sources.
dependency-policy:
    cargo deny --locked check advisories licenses sources

# Check GitHub Actions syntax and security.
workflow-integrity:
    jactionlint
    zizmor --offline --strict-collection .

# Preview Clippy lints expected in the next stable Rust release.
beta-clippy:
    rustup run beta cargo clippy --locked --all-targets --all-features -- -D warnings
