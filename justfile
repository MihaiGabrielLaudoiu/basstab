set shell := ["bash", "-uc"]

build:
    cargo build --release

test:
    cargo test --release

eval:
    cargo test --release --test eval -- --nocapture

run file="bass.wav":
    nice -n 19 cargo run --release -- {{file}}

ci:
    cargo fmt --check
    nice -n 19 cargo clippy --release --all-targets -- -D warnings
    nice -n 19 cargo test --release