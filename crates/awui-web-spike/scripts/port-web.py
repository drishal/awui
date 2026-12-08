#!/usr/bin/env python3
"""Refresh protocol copies and their fixture-only dependency declarations."""
from pathlib import Path
import shutil

root = Path(__file__).resolve().parents[1]
repo = root.parents[1]
chat = root / "deps/awui-chat"
client = root / "deps/awui-client"
for source, destination in (("awui-chat", chat), ("awui-client", client)):
    shutil.copytree(repo / "crates" / source, destination, ignore=shutil.ignore_patterns("Cargo.lock", "target"), dirs_exist_ok=True)


def edit(path: Path, replacements: list[tuple[str, str]]) -> None:
    text = path.read_text()
    for old, new in replacements:
        if old not in text:
            raise RuntimeError(f"missing expected text in {path}: {old!r}")
        text = text.replace(old, new, 1)
    path.write_text(text)


(chat / "Cargo.toml").write_text("""[package]
name = "awui-web-spike-chat"
version = "0.1.0"
edition = "2024"
license = "MIT"
publish = false

[features]
default = []
native = ["dep:awui-web-spike-client"]
chat-theme = []

[dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
awui-web-spike-client = { path = "../awui-client", optional = true }

[dev-dependencies]
awui-web-spike-client = { path = "../awui-client" }
""")
edit(client / "Cargo.toml", [
    ('name = "awui-client"', 'name = "awui-web-spike-client"'),
    ("version.workspace = true", 'version = "0.1.0"'),
    ("edition.workspace = true", 'edition = "2024"'),
    ("license.workspace = true", 'license = "MIT"'),
    ("publish.workspace = true", "publish = false"),
    ("serde.workspace = true", 'serde = { version = "1", features = ["derive"] }'),
    ("serde_json.workspace = true", 'serde_json = "1"'),
])
edit(chat / "src/lib.rs", [
    ("pub mod session;", '#[cfg(feature = "native")]\npub mod session;'),
    ("pub mod fold;", "mod answer;\npub use answer::Answer;\npub mod fold;"),
])
# The copy is one directory deeper than crates/awui-chat. Keep recorded fixture
# bytes under its own tests directory so compile_checked tests never read /tmp.
shutil.copytree(repo / "tests/fixtures/chats", root / "deps/tests/fixtures/chats", dirs_exist_ok=True)
edit(chat / "src/fold.rs", [("/../../tests/fixtures/chats/", "/../tests/fixtures/chats/")])
for source in (chat / "src").glob("*.rs"):
    if "awui_client::" in source.read_text():
        edit(source, [("awui_client::", "awui_web_spike_client::")])
edit(chat / "src/session.rs", [
    ("use serde_json::{Value, json};", "use serde_json::{Value, json};\npub use crate::Answer;"),
    ("/// What the person pressed on a request.\n#[derive(Clone, Debug, PartialEq, Eq)]\npub enum Answer {\n    Approve,\n    Deny,\n    Choice(String),\n}", ""),
])
