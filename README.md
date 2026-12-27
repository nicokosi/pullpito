# pullpito 🐙 [![Build Status](https://github.com/nicokosi/pullpito/actions/workflows/ci.yml/badge.svg)](https://github.com/nicokosi/pullpito/actions/workflows/ci.yml)

Command-line for GitHub pull request statistics, similar to [hubstats](https://github.com/nicokosi/hubstats).

Implemented while learning [Rust](https://www.rust-lang.org/) 🦀, reading [The Rust Programming Language](https://doc.rust-lang.org/stable/book/second-edition/) 🎓.

## Pre-requisite

Install the [`rustup` Rust toolchain](https://rustup.rs/).

## Run

In order to display pull request events for a **single** public GitHub repository, run `cargo --repository $org/$repo` or `cargo -r $org/$repo`.

For instance, running `cargo run --quiet -- --repository python/peps` will display an output like:

```text
pull requests for "python/peps" ->
  opened per author:
    ssbarnea: 1
    emilyemorehouse: 2
  commented per author:
    brettcannon: 2
  closed per author:
    brettcannon: 2
    gvanrossum: 6
 ```

For a **private** GitHub repository, run `cargo run -- --repository $org/$repo --token $token`.

For **several** GitHub repositories, use several `repository` arguments: `cargo run -- --repository $repo1 --repository $repo2`.

By default, counts cover the last week. Use one of these options to change
the start of the interval for all requested repositories. Events at the
cutoff are included. Days are 24-hour periods and weeks are seven days.

```sh
cargo run -- -r python/peps --since-days 3
cargo run -- -r python/peps --since-weeks 2
cargo run -- -r python/peps --since 2024-03-01T12:00:00Z
```

Use a timestamp with a time zone for `--since`. Both `+02:00` and `+0200`
offsets are accepted. The [GitHub Events API](https://docs.github.com/en/rest/activity/events)
returns at most 300 events per repository from the last 30 days, including
non-PR activity. Pullpito warns on stderr if all 300 events fall in the
requested interval or the interval extends past 30 days.

For more information, run `cargo run -- --help`.

## Install

Run `cargo install --path .`. You can then run the `target/release/pullpito` command directly.

## Development cheat-sheet

- Compile and run tests: `cargo test`
- Format all the code: `cargo fmt`
- Run the linter: `cargo clippy`
