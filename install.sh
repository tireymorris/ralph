#!/bin/sh
# Install this checkout of ralph into ~/.cargo/bin, replacing any copy already there.
set -eu
cd "$(dirname "$0")"
exec cargo install --locked --force --path crates/ralph-app
