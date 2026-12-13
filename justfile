# Commands for the Rust port. `just` lists them. Everything runs inside `devenv shell` on the maintainer's machine.

default:
    @just --list

# Build and test the Rust workspace.
test:
    cargo test --workspace -j6

# Typecheck the TypeScript projects (server, web, tests, atui).
typecheck:
    npm run typecheck

# The unchanged browser suite against the Rust server, in parallel shards (~9 min).
e2e-fast:
    npm run test:e2e:fast

# Build the native desktop client (its own workspace). `fast` is release codegen without
# cross-crate LTO: the profile Cargo.toml recommends for installing on this machine.
rune:
    cd crates/awui-rune && cargo build --profile fast -j6

# A headless still of one Rune scene: `just still usage /tmp/usage.png`.
still scene out:
    cd crates/awui-rune && cargo run -q -- --scene {{scene}} --snap {{out}}
